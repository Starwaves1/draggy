//! Boots a Virtualization framework VM from a JSON spec and bridges a Unix socket to its vsock. Only this launcher
//! has the framework's entitlement, never the app. A guest kernel panic ends it, as the VM restarts and strands runs.

use std::io::{self, PipeReader, PipeWriter, Read, Write};
use std::net::Shutdown;
use std::os::fd::{BorrowedFd, IntoRawFd};
use std::os::raw::c_int;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::{mpsc, OnceLock};
use std::time::Duration;

use block2::RcBlock;
use dispatch2::{run_on_main, MainThreadBound};
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{define_class, msg_send, AllocAnyThread, ClassType, MainThreadMarker};
use objc2_foundation::{NSArray, NSError, NSFileHandle, NSString, NSURL};
use objc2_virtualization::*;
use serde::Deserialize;

/// What core's vz backend sends. Paths are host paths.
#[derive(Debug, Deserialize)]
pub struct VzSpec {
    pub kernel: String,
    pub initramfs: String,
    pub root_disk: String,
    pub root_read_only: bool,
    pub vcpus: u8,
    pub ram_mib: u32,
    pub project: String,
    pub agent_dir: String,
    /// Unix socket the helper listens on; each connection becomes one vsock connection to `port`.
    pub socket: String,
    pub port: u32,
    pub net: bool,
}

/// sun_path holds 104 bytes on macOS, the last one the terminating NUL.
const MAX_SOCKET_PATH: usize = 103;
const PARENT_POLL: Duration = Duration::from_millis(100);
const ACCEPT_RETRY: Duration = Duration::from_millis(50);
/// Opens every kernel panic report and names its reason; with panic=-1 the guest restarts right after the report.
const PANIC: &[u8] = b"Kernel panic - not syncing";
/// The reason after PANIC arrives a few bytes at a time; this long is allowed for the rest of its line.
const PANIC_REASON_WAIT: Duration = Duration::from_millis(200);
const RLIMIT_NOFILE: c_int = 8;
/// OPEN_MAX in sys/syslimits.h; the launcher asks for no more descriptors than this, enough for thousands of runs.
const OPEN_MAX: u64 = 10240;
/// Descriptors the launcher and the framework hold besides runs; about 10 when idle.
const RESERVED_FDS: u64 = 64;
/// A run holds its host and vsock connections, and briefly a third while connect hands one over.
const FDS_PER_RUN: u64 = 3;
/// Each run holds two threads and macOS gives a process a few thousand, so runs stop here before threads run out.
const MAX_RUNS: u64 = 1024;

#[repr(C)]
struct RLimit {
    current: u64,
    max: u64,
}

extern "C" {
    fn umask(mask: u16) -> u16;
    fn getrlimit(resource: c_int, limit: *mut RLimit) -> c_int;
    fn setrlimit(resource: c_int, limit: *const RLimit) -> c_int;
}

struct Machine {
    vm: Retained<VZVirtualMachine>,
    /// The VM holds its delegate weakly, so it lives here.
    _watcher: Retained<Watcher>,
}

/// Set once on the main thread; the framework only accepts calls on the VM's queue, which is the main queue.
static MACHINE: OnceLock<MainThreadBound<Machine>> = OnceLock::new();

define_class!(
    // SAFETY: NSObject has no subclassing requirements and Watcher has no Drop.
    #[unsafe(super(NSObject))]
    #[name = "DraggySandboxVmWatcher"]
    struct Watcher;

    unsafe impl NSObjectProtocol for Watcher {}

    unsafe impl VZVirtualMachineDelegate for Watcher {
        #[unsafe(method(guestDidStopVirtualMachine:))]
        fn guest_did_stop(&self, _vm: &VZVirtualMachine) {
            fail("the guest stopped");
        }

        #[unsafe(method(virtualMachine:didStopWithError:))]
        fn did_stop_with_error(&self, _vm: &VZVirtualMachine, error: &NSError) {
            fail(&format!("the VM stopped: {}", error.localizedDescription()));
        }
    }
);

impl Watcher {
    fn new() -> Retained<Self> {
        // SAFETY: plain NSObject construction; Watcher has no instance variables to set.
        unsafe { msg_send![Self::class(), new] }
    }
}

fn fail(message: &str) -> ! {
    // eprintln! panics when the parent took stderr's read end with it, and the exit must still happen.
    let _ = writeln!(io::stderr(), "sandbox: {message}");
    std::process::exit(65)
}

fn url(path: &str) -> Retained<NSURL> {
    NSURL::fileURLWithPath(&NSString::from_str(path))
}

/// Checks the spec before anything starts, so a bad path fails with its name instead of a vague framework error.
pub fn validate(spec: &VzSpec) -> Result<(), String> {
    let files = [
        ("kernel", &spec.kernel),
        ("initramfs", &spec.initramfs),
        ("root disk", &spec.root_disk),
    ];
    for (what, path) in files {
        let meta = std::fs::metadata(path).map_err(|error| format!("{what} {path}: {error}"))?;
        if !meta.is_file() {
            return Err(format!("{what} {path}: not a file"));
        }
    }
    for (what, path) in [
        ("project", &spec.project),
        ("agent folder", &spec.agent_dir),
    ] {
        let meta = std::fs::metadata(path).map_err(|error| format!("{what} {path}: {error}"))?;
        if !meta.is_dir() {
            return Err(format!("{what} {path}: not a folder"));
        }
    }
    if spec.vcpus == 0 {
        return Err("the VM needs at least one vCPU".into());
    }
    if spec.socket.len() > MAX_SOCKET_PATH {
        return Err(format!("socket path longer than {MAX_SOCKET_PATH} bytes"));
    }
    Ok(())
}

/// Only fixed words and the port reach the guest kernel, never a path or anything else from the caller.
fn command_line(spec: &VzSpec) -> String {
    let root = if spec.root_read_only { "ro" } else { "rw" };
    format!(
        "console=hvc0 loglevel=4 panic=-1 {root} draggy.port={}",
        spec.port
    )
}

fn configure(
    spec: &VzSpec,
    console_pipe: PipeWriter,
) -> Result<Retained<VZVirtualMachineConfiguration>, String> {
    // SAFETY: each call matches the framework's Objective-C signature, and every object passed is live and retained.
    unsafe {
        let boot =
            VZLinuxBootLoader::initWithKernelURL(VZLinuxBootLoader::alloc(), &url(&spec.kernel));
        boot.setInitialRamdiskURL(Some(&url(&spec.initramfs)));
        boot.setCommandLine(&NSString::from_str(&command_line(spec)));

        let config = VZVirtualMachineConfiguration::new();
        config.setBootLoader(Some(&boot));
        config.setCPUCount(spec.vcpus.into());
        config.setMemorySize(u64::from(spec.ram_mib) * 1024 * 1024);

        let console = VZVirtioConsoleDeviceSerialPortConfiguration::new();
        let output = NSFileHandle::initWithFileDescriptor_closeOnDealloc(
            NSFileHandle::alloc(),
            console_pipe.into_raw_fd(),
            true,
        );
        let attachment =
            VZFileHandleSerialPortAttachment::initWithFileHandleForReading_fileHandleForWriting(
                VZFileHandleSerialPortAttachment::alloc(),
                None,
                Some(&output),
            );
        console.setAttachment(Some(&attachment));
        config.setSerialPorts(&NSArray::from_retained_slice(&[Retained::into_super(
            console,
        )]));

        let disk = VZDiskImageStorageDeviceAttachment::initWithURL_readOnly_error(
            VZDiskImageStorageDeviceAttachment::alloc(),
            &url(&spec.root_disk),
            spec.root_read_only,
        )
        .map_err(|error| {
            format!(
                "root disk {}: {}",
                spec.root_disk,
                error.localizedDescription()
            )
        })?;
        let block = VZVirtioBlockDeviceConfiguration::initWithAttachment(
            VZVirtioBlockDeviceConfiguration::alloc(),
            &disk,
        );
        config.setStorageDevices(&NSArray::from_retained_slice(&[Retained::into_super(
            block,
        )]));

        let share = |tag: &str, path: &str, read_only: bool| {
            let device = VZVirtioFileSystemDeviceConfiguration::initWithTag(
                VZVirtioFileSystemDeviceConfiguration::alloc(),
                &NSString::from_str(tag),
            );
            let folder = VZSharedDirectory::initWithURL_readOnly(
                VZSharedDirectory::alloc(),
                &url(path),
                read_only,
            );
            let single =
                VZSingleDirectoryShare::initWithDirectory(VZSingleDirectoryShare::alloc(), &folder);
            device.setShare(Some(&single));
            Retained::into_super(device)
        };
        config.setDirectorySharingDevices(&NSArray::from_retained_slice(&[
            share("agent", &spec.agent_dir, true),
            share("project", &spec.project, false),
        ]));
        config.setSocketDevices(&NSArray::from_retained_slice(&[Retained::into_super(
            VZVirtioSocketDeviceConfiguration::new(),
        )]));
        // Without entropy python blocks for seconds at startup waiting for the kernel's random pool.
        config.setEntropyDevices(&NSArray::from_retained_slice(&[Retained::into_super(
            VZVirtioEntropyDeviceConfiguration::new(),
        )]));
        if spec.net {
            let net = VZVirtioNetworkDeviceConfiguration::new();
            net.setAttachment(Some(&VZNATNetworkDeviceAttachment::new()));
            config.setNetworkDevices(&NSArray::from_retained_slice(&[Retained::into_super(net)]));
        }
        config.validateWithError().map_err(|error| {
            format!(
                "the VM configuration is invalid: {}",
                error.localizedDescription()
            )
        })?;
        Ok(config)
    }
}

/// Asks the guest for a connection to `port`. None when nothing listens there yet.
fn connect(port: u32) -> Option<UnixStream> {
    let (sender, receiver) = mpsc::channel();
    run_on_main(move |mtm| {
        let machine = MACHINE.get()?.get(mtm);
        // SAFETY: called on the VM's queue; the configuration added exactly one virtio socket device.
        let device = unsafe { machine.vm.socketDevices() }
            .firstObject()?
            .downcast::<VZVirtioSocketDevice>()
            .ok()?;
        let done = RcBlock::new(
            move |connection: *mut VZVirtioSocketConnection, _: *mut NSError| {
                // SAFETY: the framework passes a live connection or null; its descriptor is open until close().
                let stream = unsafe { connection.as_ref() }.and_then(|connection| unsafe {
                    let raw = connection.fileDescriptor();
                    let fd = (raw >= 0).then(|| BorrowedFd::borrow_raw(raw).try_clone_to_owned());
                    connection.close();
                    fd.and_then(Result::ok)
                });
                let _ = sender.send(stream);
            },
        );
        // SAFETY: called on the VM's queue, which also runs the completion block.
        unsafe { device.connectToPort_completionHandler(port, &done) };
        Some(())
    })?;
    receiver.recv().ok().flatten().map(UnixStream::from)
}

/// Copies one way until either end closes, then closes both, so a hang-up on one side reaches the other.
fn pipe(mut from: &UnixStream, mut to: &UnixStream) {
    let _ = io::copy(&mut from, &mut to);
    let _ = from.shutdown(Shutdown::Both);
    let _ = to.shutdown(Shutdown::Both);
}

fn bridge(host: UnixStream, port: u32) {
    // A connection made before the guest listens closes at once; core's ping loop retries.
    let Some(guest) = connect(port) else {
        return;
    };
    std::thread::scope(|scope| {
        // Without a second thread the run cannot be served; returning closes both ends.
        let other = std::thread::Builder::new().spawn_scoped(scope, || pipe(&host, &guest));
        if other.is_ok() {
            pipe(&guest, &host);
        }
    });
}

/// Runs at most `runs` bridges at once: the framework aborts the process when it runs out of descriptors, so a
/// connection past that waits in the listen backlog.
fn serve(listener: UnixListener, port: u32, runs: u64) {
    let (release, slots) = mpsc::channel();
    for _ in 0..runs {
        let _ = release.send(());
    }
    while slots.recv().is_ok() {
        match listener.accept() {
            Ok((host, _)) => {
                let done = release.clone();
                let bridged = std::thread::Builder::new().spawn(move || {
                    bridge(host, port);
                    let _ = done.send(());
                });
                // A thread that cannot start drops the connection with the closure, and the slot comes back here.
                if bridged.is_err() {
                    let _ = release.send(());
                    std::thread::sleep(ACCEPT_RETRY);
                }
            }
            Err(_) => {
                let _ = release.send(());
                std::thread::sleep(ACCEPT_RETRY);
            }
        }
    }
}

/// A GUI app's children start with a soft limit of 256 descriptors; returns the limit in force, at most OPEN_MAX.
fn raise_descriptor_limit() -> u64 {
    let mut limit = RLimit { current: 0, max: 0 };
    // SAFETY: getrlimit writes one RLimit, which outlives the call.
    if unsafe { getrlimit(RLIMIT_NOFILE, &mut limit) } != 0 {
        return 0;
    }
    let wanted = limit.max.min(OPEN_MAX);
    let raised = RLimit {
        current: wanted,
        max: limit.max,
    };
    // SAFETY: setrlimit only reads the RLimit, which outlives the call.
    if wanted > limit.current && unsafe { setrlimit(RLIMIT_NOFILE, &raised) } == 0 {
        return wanted;
    }
    limit.current.min(OPEN_MAX)
}

/// Copies the guest console to stderr, and ends the launcher when the guest kernel panics, once its reason is copied.
fn watch_console(mut console: PipeReader) {
    let mut buffer = [0u8; 8192];
    let mut recent = Vec::new();
    let mut panicked = false;
    loop {
        let count = match console.read(&mut buffer) {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Ok(0) | Err(_) => return,
            Ok(count) => count,
        };
        let _ = io::stderr().write_all(&buffer[..count]);
        recent.extend_from_slice(&buffer[..count]);
        if !panicked {
            let Some(at) = recent.windows(PANIC.len()).position(|seen| seen == PANIC) else {
                recent.drain(..recent.len().saturating_sub(PANIC.len()));
                continue;
            };
            panicked = true;
            recent.drain(..at);
            let timer = std::thread::Builder::new().spawn(|| {
                std::thread::sleep(PANIC_REASON_WAIT);
                fail("the guest kernel panicked");
            });
            if timer.is_err() {
                fail("the guest kernel panicked");
            }
        }
        if recent.contains(&b'\n') {
            fail("the guest kernel panicked");
        }
    }
}

/// macOS has no parent-death signal, so this polls: a parent that dies hands the helper to launchd.
fn watch_parent() {
    let parent = std::os::unix::process::parent_id();
    if parent == 1 {
        fail("the parent process is gone");
    }
    std::thread::spawn(move || loop {
        std::thread::sleep(PARENT_POLL);
        if std::os::unix::process::parent_id() != parent {
            fail("the parent process is gone");
        }
    });
}

/// Boots the VM and serves the socket. Returns only on an error; otherwise the process exits when the VM ends.
pub fn run(spec: &VzSpec) -> Result<(), String> {
    validate(spec)?;
    let mtm = MainThreadMarker::new().ok_or("the VM must start on the main thread")?;
    watch_parent();
    let runs =
        (raise_descriptor_limit().saturating_sub(RESERVED_FDS) / FDS_PER_RUN).clamp(1, MAX_RUNS);
    let (console, console_writer) = io::pipe().map_err(|error| format!("console pipe: {error}"))?;
    let config = configure(spec, console_writer)?;
    std::thread::spawn(move || watch_console(console));
    // SAFETY: umask only swaps the process's mask, so the socket is born owner-only; the old mask comes back next.
    let mask = unsafe { umask(0o177) };
    let listener = UnixListener::bind(&spec.socket);
    // SAFETY: as above.
    unsafe { umask(mask) };
    let listener = listener.map_err(|error| format!("socket {}: {error}", spec.socket))?;
    let watcher = Watcher::new();
    // SAFETY: on the main thread, whose queue the VM uses when none is given.
    let vm = unsafe { VZVirtualMachine::initWithConfiguration(VZVirtualMachine::alloc(), &config) };
    // SAFETY: the watcher lives in MACHINE as long as the VM does.
    unsafe { vm.setDelegate(Some(ProtocolObject::from_ref(&*watcher))) };
    let machine = MACHINE.get_or_init(|| {
        MainThreadBound::new(
            Machine {
                vm,
                _watcher: watcher,
            },
            mtm,
        )
    });
    let port = spec.port;
    let started = RcBlock::new(move |error: *mut NSError| {
        // SAFETY: the framework passes a live error or null.
        if let Some(error) = unsafe { error.as_ref() } {
            fail(&format!(
                "the VM did not start: {}",
                error.localizedDescription()
            ));
        }
        let listener = listener
            .try_clone()
            .unwrap_or_else(|error| fail(&error.to_string()));
        std::thread::spawn(move || serve(listener, port, runs));
    });
    // SAFETY: on the main thread, the VM's queue.
    unsafe { machine.get(mtm).vm.startWithCompletionHandler(&started) };
    dispatch2::dispatch_main()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(dir: &std::path::Path) -> VzSpec {
        let file = dir.join("file");
        std::fs::write(&file, b"").expect("writes");
        let file = file.to_string_lossy().into_owned();
        let folder = dir.to_string_lossy().into_owned();
        VzSpec {
            kernel: file.clone(),
            initramfs: file.clone(),
            root_disk: file,
            root_read_only: true,
            vcpus: 1,
            ram_mib: 512,
            project: folder.clone(),
            agent_dir: folder.clone(),
            socket: format!("{folder}/agent.sock"),
            port: 1100,
            net: false,
        }
    }

    #[test]
    fn refuses_a_bad_spec_before_anything_starts() {
        let dir = std::env::temp_dir().join(format!("draggy-vz-spec-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        assert!(validate(&spec(&dir)).is_ok());
        let missing = VzSpec {
            kernel: dir.join("missing").to_string_lossy().into_owned(),
            ..spec(&dir)
        };
        let error = validate(&missing).expect_err("refused");
        assert!(error.starts_with("kernel "), "{error}");
        let folder_as_disk = VzSpec {
            root_disk: dir.to_string_lossy().into_owned(),
            ..spec(&dir)
        };
        assert!(validate(&folder_as_disk).is_err());
        let file_as_project = VzSpec {
            project: spec(&dir).kernel,
            ..spec(&dir)
        };
        assert!(validate(&file_as_project).is_err());
        assert!(validate(&VzSpec {
            vcpus: 0,
            ..spec(&dir)
        })
        .is_err());
        let long = VzSpec {
            socket: format!("/{}", "s".repeat(MAX_SOCKET_PATH)),
            ..spec(&dir)
        };
        assert!(validate(&long).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_kernel_command_line_holds_only_fixed_words_and_the_port() {
        let dir = std::env::temp_dir().join(format!("draggy-vz-line-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let mut spec = spec(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            command_line(&spec),
            "console=hvc0 loglevel=4 panic=-1 ro draggy.port=1100"
        );
        spec.root_read_only = false;
        assert_eq!(
            command_line(&spec),
            "console=hvc0 loglevel=4 panic=-1 rw draggy.port=1100"
        );
    }
}
