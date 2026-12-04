//! Boots a libkrun VM from a JSON spec and becomes it: krun_start_enter never returns, so this runs as its own
//! process. libkrun is loaded at run time, so nothing links against it and builds without it still work.

use std::ffi::{c_char, c_int, c_void, CString};
use std::fs::{File, TryLockError};
use std::path::Path;
use std::time::{Duration, Instant};

use serde::Deserialize;

/// What core's krun backend sends. Paths are host paths; `exec` and `args` start the guest agent.
#[derive(Debug, Deserialize)]
pub struct VmSpec {
    pub lib_dir: String,
    pub root_disk: String,
    pub root_read_only: bool,
    /// A project's writable layer, attached as the second disk. Locked like a writable root disk.
    #[serde(default)]
    pub layer: Option<String>,
    pub vcpus: u8,
    pub ram_mib: u32,
    pub project: String,
    /// The project's git folder, shared read-only under the tag `git`, since the host runs hooks and config from it.
    #[serde(default)]
    pub git: Option<String>,
    pub agent_dir: String,
    pub socket: String,
    pub port: u32,
    /// Core's pid; the VM exits once its parent is no longer this process.
    pub parent: u32,
    /// With the network on, the port the guest connects to for the host's proxy.
    pub proxy: Option<GuestPort>,
    pub exec: String,
    pub args: Vec<String>,
    pub env: Vec<String>,
}

/// A vsock port the guest connects to, which libkrun carries to a unix socket the host listens on.
#[derive(Debug, Deserialize)]
pub struct GuestPort {
    pub port: u32,
    pub socket: String,
}

const RTLD_NOW: c_int = 2;
const RTLD_GLOBAL: c_int = 0x100;
/// libkrun puts argv and env on the guest kernel command line: a newline panics it, and ~1600 bytes hang the VM.
const MAX_CMDLINE: usize = 1024;

#[link(name = "dl")]
extern "C" {
    fn dlopen(path: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    fn dlerror() -> *const c_char;
    fn getppid() -> c_int;
    fn _exit(code: c_int) -> !;
}

/// Exit code when another VM has the root disk open; core reads it as `SandboxError::InUse`.
pub const IN_USE: i32 = 75;
/// How long a disk is retried while its lock holder is exiting, as a VM killed a moment ago.
const DYING_WAIT: Duration = Duration::from_secs(30);
/// How long a disk is retried when `/proc/locks` does not name its holder, as on some network file systems.
const UNKNOWN_WAIT: Duration = Duration::from_secs(2);

/// Why the VM did not start.
#[derive(Debug)]
pub enum Failure {
    /// Another process holds the root disk's lock.
    InUse,
    Other(String),
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self::Other(message)
    }
}

/// Locks the root disk with flock for as long as the returned file is open. The kernel drops the lock when the
/// process dies, so a killed VM never leaves a stale one. libkrun takes none, and two VMs writing one disk corrupt it.
/// A writable disk is opened for writing: on NFS an exclusive flock needs that.
pub fn lock_disk(path: &Path, read_only: bool) -> Result<File, Failure> {
    let file = File::options()
        .read(true)
        .write(!read_only)
        .open(path)
        .map_err(|error| format!("{}: {error}", path.display()))?;
    let waited = Instant::now();
    loop {
        let locked = if read_only {
            file.try_lock_shared()
        } else {
            file.try_lock()
        };
        let wait = match locked {
            Ok(()) if still_named(&file, path) => return Ok(file),
            Ok(()) => {
                return Err(format!(
                    "{} was deleted or replaced as the VM started",
                    path.display()
                )
                .into())
            }
            Err(TryLockError::WouldBlock) => match holder(&file) {
                Holder::Alive => Duration::ZERO,
                // A VM whose boot was abandoned is killed, and its lock goes once it has exited.
                Holder::Exiting => DYING_WAIT,
                Holder::Unknown => UNKNOWN_WAIT,
            },
            Err(TryLockError::Error(error)) => {
                return Err(format!("locking {}: {error}", path.display()).into())
            }
        };
        if waited.elapsed() >= wait {
            return Err(Failure::InUse);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Whether `path` still names `file`: another process may have deleted or replaced it between the open and the lock.
fn still_named(file: &File, path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (file.metadata(), std::fs::metadata(path)) {
        (Ok(held), Ok(named)) => held.dev() == named.dev() && held.ino() == named.ino(),
        _ => false,
    }
}

/// What holds a lock another process has on a file.
#[derive(Debug, PartialEq)]
enum Holder {
    Alive,
    Exiting,
    /// `/proc/locks` names no holder this process can see.
    Unknown,
}

/// Finds the holders of `file`'s flock in `/proc/locks`. Alive if any is, so a shared lock with one live reader counts.
fn holder(file: &File) -> Holder {
    use std::os::unix::fs::MetadataExt;
    let (Ok(meta), Ok(locks)) = (file.metadata(), std::fs::read_to_string("/proc/locks")) else {
        return Holder::Unknown;
    };
    let dev = meta.dev();
    let (major, minor) = (
        ((dev >> 8) & 0xfff) | ((dev >> 32) & !0xfff),
        (dev & 0xff) | ((dev >> 12) & !0xff),
    );
    let inode = format!("{major:02x}:{minor:02x}:{}", meta.ino());
    let mut found = Holder::Unknown;
    for line in locks.lines() {
        // A waiter's line has "->" in its second field; only holders count.
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.get(1) != Some(&"FLOCK") || fields.get(5) != Some(&inode.as_str()) {
            continue;
        }
        match fields
            .get(4)
            .and_then(|pid| pid.parse::<u32>().ok())
            .map(exiting)
        {
            Some(false) => return Holder::Alive,
            Some(true) => found = Holder::Exiting,
            None => {}
        }
    }
    found
}

/// Whether process `pid` is killed, exiting or gone: SIGKILL pending, a zombie, or `PF_EXITING`. Read in that
/// order, so a kill that is delivered between the two reads is still seen.
fn exiting(pid: u32) -> bool {
    let (Ok(status), Ok(stat)) = (
        std::fs::read_to_string(format!("/proc/{pid}/status")),
        std::fs::read_to_string(format!("/proc/{pid}/stat")),
    ) else {
        return true;
    };
    let killed = status
        .lines()
        .filter_map(|line| {
            line.strip_prefix("SigPnd:")
                .or_else(|| line.strip_prefix("ShdPnd:"))
        })
        .filter_map(|mask| u64::from_str_radix(mask.trim(), 16).ok())
        .any(|mask| mask & (1 << 8) != 0);
    // The command name may hold spaces and parentheses, so the fields start after the last ')'.
    let fields: Vec<&str> = stat
        .rsplit_once(')')
        .map_or(Vec::new(), |(_, rest)| rest.split_whitespace().collect());
    let flags = fields.get(6).and_then(|flags| flags.parse::<u64>().ok());
    killed
        || matches!(fields.first(), Some(&"Z" | &"X"))
        || flags.is_some_and(|flags| flags & 0x4 != 0)
}

fn last_dl_error() -> String {
    // SAFETY: dlerror returns null or a valid C string owned by libdl.
    let text = unsafe { dlerror() };
    if text.is_null() {
        return "unknown dlopen error".into();
    }
    // SAFETY: checked non-null above.
    unsafe { std::ffi::CStr::from_ptr(text) }
        .to_string_lossy()
        .into_owned()
}

fn open(path: &Path) -> Result<*mut c_void, String> {
    let path = cstr(&path.to_string_lossy())?;
    // SAFETY: a valid C string; the handle is never closed, as the process becomes the VM.
    let handle = unsafe { dlopen(path.as_ptr(), RTLD_NOW | RTLD_GLOBAL) };
    if handle.is_null() {
        return Err(last_dl_error());
    }
    Ok(handle)
}

fn cstr(text: &str) -> Result<CString, String> {
    CString::new(text).map_err(|_| format!("NUL byte in {text:?}"))
}

/// Looks up `name` and casts it to the function type `F`, which the caller matches to libkrun.h.
fn symbol<F: Copy>(lib: *mut c_void, name: &str) -> Result<F, String> {
    let cname = cstr(name)?;
    // SAFETY: lib is a live handle and cname a valid C string.
    let address = unsafe { dlsym(lib, cname.as_ptr()) };
    if address.is_null() {
        return Err(format!("libkrun has no {name}"));
    }
    // SAFETY: F is a function pointer type with the signature libkrun.h declares for `name`.
    Ok(unsafe { std::mem::transmute_copy::<*mut c_void, F>(&address) })
}

fn check(name: &str, code: i32) -> Result<(), String> {
    if code < 0 {
        return Err(format!("{name} failed: {code}"));
    }
    Ok(())
}

type Ctx = unsafe extern "C" fn() -> i32;
type VmConfig = unsafe extern "C" fn(u32, u8, u32) -> i32;
type AddDisk = unsafe extern "C" fn(u32, *const c_char, *const c_char, bool) -> i32;
type Remount = unsafe extern "C" fn(u32, *const c_char, *const c_char, *const c_char) -> i32;
type AddFs = unsafe extern "C" fn(u32, *const c_char, *const c_char) -> i32;
type AddFs3 = unsafe extern "C" fn(u32, *const c_char, *const c_char, u64, bool) -> i32;
type CtxOnly = unsafe extern "C" fn(u32) -> i32;
type AddVsock = unsafe extern "C" fn(u32, u32) -> i32;
type VsockPort = unsafe extern "C" fn(u32, u32, *const c_char, bool) -> i32;
type Workdir = unsafe extern "C" fn(u32, *const c_char) -> i32;
type Exec =
    unsafe extern "C" fn(u32, *const c_char, *const *const c_char, *const *const c_char) -> i32;

/// Checks what would break libkrun's kernel command line, before anything starts.
pub fn validate(spec: &VmSpec) -> Result<(), String> {
    let words = spec.args.iter().chain(&spec.env).chain([&spec.exec]);
    let total: usize = words.clone().map(|word| word.len() + 1).sum();
    if words.clone().any(|word| word.contains('\n')) || total > MAX_CMDLINE {
        return Err("the guest command line must be one short line".into());
    }
    Ok(())
}

/// Exits once core does. The parent death signal would fire when core's spawning thread ends instead, which tokio
/// retires while the VM runs.
fn die_with(parent: u32) -> Result<(), String> {
    // SAFETY: getppid cannot fail.
    let alive = move || u32::try_from(unsafe { getppid() }).ok() == Some(parent);
    if !alive() {
        return Err("core exited before the VM started".into());
    }
    std::thread::spawn(move || {
        while alive() {
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
        // SAFETY: ends the process at once, as the guest's own exit does.
        unsafe { _exit(1) }
    });
    Ok(())
}

/// Configures the VM and enters it. Returns only on an error; the process exits with the guest otherwise.
pub fn run(spec: &VmSpec) -> Result<(), Failure> {
    validate(spec)?;
    die_with(spec.parent)?;
    // Held until the process ends, since krun_start_enter never returns.
    let _disk = lock_disk(Path::new(&spec.root_disk), spec.root_read_only)?;
    let _layer = spec
        .layer
        .as_deref()
        .map(|layer| lock_disk(Path::new(layer), false))
        .transpose()?;
    let dir = Path::new(&spec.lib_dir);
    // libkrun dlopens libkrunfw by soname; loading it first by full path makes that find this copy.
    open(&dir.join("libkrunfw.so.5"))?;
    let lib = open(&dir.join("libkrun.so.1"))?;

    let root_disk = cstr(&spec.root_disk)?;
    let layer = spec.layer.as_deref().map(cstr).transpose()?;
    let project = cstr(&spec.project)?;
    let agent_dir = cstr(&spec.agent_dir)?;
    let socket = cstr(&spec.socket)?;
    let exec = cstr(&spec.exec)?;
    let proxy = spec
        .proxy
        .as_ref()
        .map(|proxy| Ok::<_, String>((proxy.port, cstr(&proxy.socket)?)))
        .transpose()?;
    let args: Vec<CString> = spec
        .args
        .iter()
        .map(|arg| cstr(arg))
        .collect::<Result<_, _>>()?;
    let env: Vec<CString> = spec
        .env
        .iter()
        .map(|var| cstr(var))
        .collect::<Result<_, _>>()?;
    let mut argv: Vec<*const c_char> = args.iter().map(|arg| arg.as_ptr()).collect();
    argv.push(std::ptr::null());
    // A null envp would copy this process's whole environment into the guest.
    let mut envp: Vec<*const c_char> = env.iter().map(|var| var.as_ptr()).collect();
    envp.push(std::ptr::null());
    let options = if spec.root_read_only {
        Some(cstr("ro")?)
    } else {
        None
    };

    // SAFETY: every pointer below is a live C string or null-terminated array, and each type matches libkrun.h.
    unsafe {
        let ctx = symbol::<Ctx>(lib, "krun_create_ctx")?();
        check("krun_create_ctx", ctx)?;
        let ctx = ctx as u32;
        check(
            "krun_set_vm_config",
            symbol::<VmConfig>(lib, "krun_set_vm_config")?(ctx, spec.vcpus, spec.ram_mib),
        )?;
        let root_id = cstr("root")?;
        check(
            "krun_add_disk",
            symbol::<AddDisk>(lib, "krun_add_disk")?(
                ctx,
                root_id.as_ptr(),
                root_disk.as_ptr(),
                spec.root_read_only,
            ),
        )?;
        if let Some(layer) = &layer {
            let layer_id = cstr("layer")?;
            check(
                "krun_add_disk layer",
                symbol::<AddDisk>(lib, "krun_add_disk")?(
                    ctx,
                    layer_id.as_ptr(),
                    layer.as_ptr(),
                    false,
                ),
            )?;
        }
        let (device, fstype) = (cstr("/dev/vda")?, cstr("ext4")?);
        let options = options
            .as_ref()
            .map_or(std::ptr::null(), |text| text.as_ptr());
        check(
            "krun_set_root_disk_remount",
            symbol::<Remount>(lib, "krun_set_root_disk_remount")?(
                ctx,
                device.as_ptr(),
                fstype.as_ptr(),
                options,
            ),
        )?;
        let (agent_tag, project_tag) = (cstr("agent")?, cstr("project")?);
        // Read-only, so the guest cannot change the agent or fill the host's RAM-backed /tmp through it.
        check(
            "krun_add_virtiofs3 agent",
            symbol::<AddFs3>(lib, "krun_add_virtiofs3")?(
                ctx,
                agent_tag.as_ptr(),
                agent_dir.as_ptr(),
                0,
                true,
            ),
        )?;
        check(
            "krun_add_virtiofs project",
            symbol::<AddFs>(lib, "krun_add_virtiofs")?(ctx, project_tag.as_ptr(), project.as_ptr()),
        )?;
        if let Some(git) = &spec.git {
            let (git_tag, git) = (cstr("git")?, cstr(git)?);
            check(
                "krun_add_virtiofs3 git",
                symbol::<AddFs3>(lib, "krun_add_virtiofs3")?(
                    ctx,
                    git_tag.as_ptr(),
                    git.as_ptr(),
                    0,
                    true,
                ),
            )?;
        }
        // The implicit vsock carries TSI, which gives the guest the host's network, so it never runs.
        check(
            "krun_disable_implicit_vsock",
            symbol::<CtxOnly>(lib, "krun_disable_implicit_vsock")?(ctx),
        )?;
        check(
            "krun_add_vsock",
            symbol::<AddVsock>(lib, "krun_add_vsock")?(ctx, 0),
        )?;
        check(
            "krun_add_vsock_port2",
            symbol::<VsockPort>(lib, "krun_add_vsock_port2")?(
                ctx,
                spec.port,
                socket.as_ptr(),
                true,
            ),
        )?;
        if let Some((port, socket)) = &proxy {
            check(
                "krun_add_vsock_port2 proxy",
                symbol::<VsockPort>(lib, "krun_add_vsock_port2")?(
                    ctx,
                    *port,
                    socket.as_ptr(),
                    false,
                ),
            )?;
        }
        let slash = cstr("/")?;
        check(
            "krun_set_workdir",
            symbol::<Workdir>(lib, "krun_set_workdir")?(ctx, slash.as_ptr()),
        )?;
        check(
            "krun_set_exec",
            symbol::<Exec>(lib, "krun_set_exec")?(ctx, exec.as_ptr(), argv.as_ptr(), envp.as_ptr()),
        )?;
        check(
            "krun_start_enter",
            symbol::<CtxOnly>(lib, "krun_start_enter")?(ctx),
        )?;
    }
    Err(Failure::Other("krun_start_enter returned".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(args: Vec<String>) -> VmSpec {
        VmSpec {
            lib_dir: String::new(),
            root_disk: String::new(),
            root_read_only: true,
            layer: None,
            vcpus: 1,
            ram_mib: 512,
            project: String::new(),
            git: None,
            agent_dir: String::new(),
            socket: String::new(),
            port: 1,
            parent: 1,
            proxy: None,
            exec: "/usr/bin/python3".into(),
            args,
            env: vec!["PATH=/usr/bin".into()],
        }
    }

    #[test]
    fn a_disk_takes_one_writer_or_many_readers() {
        let dir = std::env::temp_dir().join(format!("draggy-lock-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let disk = dir.join("disk.ext4");
        std::fs::write(&disk, "").expect("writes");

        let writer = lock_disk(&disk, false).expect("locks");
        assert!(matches!(lock_disk(&disk, false), Err(Failure::InUse)));
        assert!(matches!(lock_disk(&disk, true), Err(Failure::InUse)));
        // Unlocked, not only closed: a child forked by a test beside may still hold a copy of the descriptor.
        writer.unlock().expect("unlocks");
        let reader = lock_disk(&disk, true).expect("reads");
        lock_disk(&disk, true).expect("a second reader");
        assert!(matches!(lock_disk(&disk, false), Err(Failure::InUse)));
        drop(reader);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The access mode in `/proc/self/fdinfo`: NFS emulates flock with byte-range locks, and a write lock needs it.
    fn access_mode(file: &File) -> u32 {
        use std::os::fd::AsRawFd;
        let info = std::fs::read_to_string(format!("/proc/self/fdinfo/{}", file.as_raw_fd()))
            .expect("fdinfo");
        let flags = info
            .lines()
            .find_map(|line| line.strip_prefix("flags:"))
            .expect("flags");
        u32::from_str_radix(flags.trim(), 8).expect("octal") & 0o3
    }

    #[test]
    fn a_writable_disk_is_locked_through_a_writable_descriptor() {
        let dir = std::env::temp_dir().join(format!("draggy-lock-mode-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let disk = dir.join("disk.ext4");
        std::fs::write(&disk, "").expect("writes");
        assert_eq!(access_mode(&lock_disk(&disk, false).expect("locks")), 0o2);
        assert_eq!(access_mode(&lock_disk(&disk, true).expect("locks")), 0o0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_live_holder_is_alive_and_a_zombie_is_exiting() {
        let dir = std::env::temp_dir().join(format!("draggy-holder-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let disk = dir.join("disk.ext4");
        std::fs::write(&disk, "").expect("writes");
        let held = lock_disk(&disk, false).expect("locks");
        let other = File::open(&disk).expect("opens");
        // /proc/locks can skip an entry while other locks change, as the launcher's retry allows for.
        assert!((0..20).any(|_| holder(&other) == Holder::Alive));
        held.unlock().expect("unlocks");
        let _ = std::fs::remove_dir_all(&dir);

        assert!(!exiting(std::process::id()));
        let child = std::process::Command::new("true").spawn().expect("true");
        // Not reaped, so it stays a zombie.
        while !exiting(child.id()) {
            std::thread::sleep(Duration::from_millis(10));
        }
        let mut child = child;
        child.wait().expect("reaps");
    }

    #[test]
    fn a_disk_deleted_or_replaced_before_its_lock_is_not_used() {
        let dir = std::env::temp_dir().join(format!("draggy-renamed-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let disk = dir.join("layer.ext4");
        std::fs::write(&disk, "").expect("writes");
        let opened = File::open(&disk).expect("opens");
        assert!(still_named(&opened, &disk));
        std::fs::remove_file(&disk).expect("deleted by another process");
        assert!(!still_named(&opened, &disk));
        std::fs::write(&disk, "").expect("a new layer at the same path");
        assert!(!still_named(&opened, &disk));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn refuses_what_would_break_the_kernel_command_line() {
        assert!(validate(&spec(vec!["-c".into(), "pass".into()])).is_ok());
        assert!(validate(&spec(vec!["a\nb".into()])).is_err());
        assert!(validate(&spec(vec!["x".repeat(2000)])).is_err());
    }
}
