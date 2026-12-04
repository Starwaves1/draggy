"""Guest agent: runs commands for the host over vsock, framed as wire.rs describes.
The host shares this file into the guest at boot, so the sandbox image stays as built.
Arguments: the vsock port to listen on, the host's proxy port or 0 with the network off, then the mounts."""

import ctypes
import fcntl
import json
import os
import selectors
import signal
import socket
import struct
import subprocess
import sys
import threading

PROJECT = "/mnt/project"
# The layer disk Linux attaches, where it is mounted, and the view commands get: the read-only image with the layer
# on top. Without a layer (macOS for now), commands run on the root disk.
LAYER_DEVICE, LAYER, ROOT = "/dev/vdb", "/mnt/layer", "/mnt/root"
# The devices a command may open. Not the disks, so no command can write the layer below its file system.
DEVICES = ("null", "zero", "full", "random", "urandom", "tty")
RELAY = ("127.0.0.1", 3128)
# Project files belong to the host's user, not guest root, so git needs safe.directory to read the repository.
DEFAULT_ENV = {"PATH": "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin", "HOME": "/root", "LANG": "C.UTF-8",
               "GIT_CONFIG_COUNT": "1", "GIT_CONFIG_KEY_0": "safe.directory", "GIT_CONFIG_VALUE_0": "*"}
libc = ctypes.CDLL(None, use_errno=True)
# Docker's default capabilities without MKNOD and NET_RAW: chown, file modes, setuid and binding low ports, but no
# mounting, raw devices, tracing or file handles, so a command cannot undo or reach under a read-only mount.
KEEP = (0, 1, 3, 4, 5, 6, 7, 8, 10, 18, 29, 31)
PR_CAPBSET_DROP, PR_CAP_AMBIENT, PR_CAP_AMBIENT_CLEAR_ALL, PR_SET_DUMPABLE = 24, 47, 4, 4
MS_RDONLY, MS_NOSUID, MS_NODEV, MS_NOEXEC, MS_REMOUNT, MS_BIND, MS_REC, MS_PRIVATE = 1, 2, 4, 8, 32, 4096, 16384, 1 << 18
MNT_DETACH, CLONE_NEWNS = 2, 0x20000
# Kernel settings a command has no need to change, read-only in the view as container runtimes make them. Writable,
# they would let a command set what the kernel starts by itself, outside the view, where the disks are.
READ_ONLY_PROC = ("sys", "sysrq-trigger", "irq", "bus", "fs")
# No user namespace, in which a command could mount a writable /proc of its own; no unprivileged BPF; kernel addresses
# hidden. Kernel attack surface no command needs.
LIMITS = {"user/max_user_namespaces": "0", "kernel/unprivileged_bpf_disabled": "1", "kernel/kptr_restrict": "1"}
FITRIM = 0xC0185879
PIVOT_ROOT = {"x86_64": 155, "aarch64": 41}[os.uname().machine]


def check(result, what):
    if result != 0:
        raise OSError(ctypes.get_errno(), what)


def mount(source, target, fstype, options=None, flags=0):
    # The image has no mount binary, so the agent calls mount(2) itself.
    if not os.path.exists(target):
        os.makedirs(target)
    data = options.encode() if options else None
    kind = fstype.encode() if fstype else None
    check(libc.mount(source.encode(), target.encode(), kind, flags, data), f"mount {source} on {target}")


def mount_read_only(item, root):
    """`tag:target` mounts a share, which the host keeps read-only; `/path:target` binds a file from one."""
    source, target = item.split(":", 1)
    if source.startswith("/"):
        mount(source, root + target, None, flags=MS_BIND)
    else:
        mount(source, root + target, "virtiofs", flags=MS_RDONLY)


def mountpoint(path):
    """A plain directory at `path`, never a link a command left in the layer, which would send a mount elsewhere."""
    if os.path.islink(path) or (os.path.lexists(path) and not os.path.isdir(path)):
        os.remove(path)
    os.makedirs(path, exist_ok=True)


def trim(path):
    """Gives blocks freed since the last boot back to the host's layer file, in a grandchild so the boot never waits
    for it. It runs only this function, with full rights since FITRIM needs them. A failed trim only costs space."""
    child = os.fork()
    if child:
        os.waitpid(child, 0)
        return
    try:
        if os.fork() == 0:
            fcntl.ioctl(os.open(path, os.O_RDONLY), FITRIM, struct.pack("QQQ", 0, 2**64 - 1, 0))
    except OSError:
        pass
    os._exit(0)


def devices():
    """A /dev for commands with only the harmless devices."""
    mount("tmpfs", ROOT + "/dev", "tmpfs", "mode=755", MS_NOSUID)
    for name in DEVICES:
        open(f"{ROOT}/dev/{name}", "w").close()
        mount(f"/dev/{name}", f"{ROOT}/dev/{name}", None, flags=MS_BIND)
    mount("devpts", ROOT + "/dev/pts", "devpts", "newinstance,ptmxmode=0666,mode=620", MS_NOSUID)
    os.symlink("pts/ptmx", ROOT + "/dev/ptmx")
    mount("tmpfs", ROOT + "/dev/shm", "tmpfs", "mode=1777", MS_NOSUID | MS_NODEV)
    for name, target in (("fd", "/proc/self/fd"), ("stdin", "/proc/self/fd/0"), ("stdout", "/proc/self/fd/1"),
                         ("stderr", "/proc/self/fd/2")):
        os.symlink(target, f"{ROOT}/dev/{name}")


def read_only(path):
    """Binds `path` onto itself read-only. Without SYS_ADMIN, no command can make it writable again."""
    mount(path, path, None, flags=MS_BIND)
    mount("none", path, None, flags=MS_BIND | MS_REMOUNT | MS_RDONLY | MS_NOSUID | MS_NODEV)


def build_view():
    """Builds the image with the layer on top at ROOT, in a mount namespace of this process's own. Init keeps the
    image, and this agent reads nothing from the layer while it has full rights."""
    check(libc.unshare(CLONE_NEWNS), "unshare")
    mount("none", "/", None, flags=MS_REC | MS_PRIVATE)
    mount(LAYER_DEVICE, LAYER, "ext4", None, MS_NOSUID | MS_NODEV)
    trim(LAYER)
    for name in ("upper", "work"):
        os.makedirs(f"{LAYER}/{name}", exist_ok=True)
    mount("overlay", ROOT, "overlay", f"lowerdir=/,upperdir={LAYER}/upper,workdir={LAYER}/work", MS_NOSUID | MS_NODEV)
    # Mounted now, so their device files can go: nothing the kernel starts later finds the disks either.
    for disk in ("/dev/vda", LAYER_DEVICE):
        os.unlink(disk)
    for name in ("proc", "sys", "dev", "mnt", "tmp"):
        mountpoint(f"{ROOT}/{name}")
    mount("proc", ROOT + "/proc", "proc", None, MS_NOSUID | MS_NODEV)
    for name in READ_ONLY_PROC:
        if os.path.exists(f"{ROOT}/proc/{name}"):
            read_only(f"{ROOT}/proc/{name}")
    view_only = MS_RDONLY | MS_NOSUID | MS_NODEV | MS_NOEXEC
    mount("sysfs", ROOT + "/sys", "sysfs", None, view_only)
    mount("cgroup2", ROOT + "/sys/fs/cgroup", "cgroup2", None, view_only)
    devices()
    # Fresh, so the project's mount points are not the layer's either.
    mount("tmpfs", ROOT + "/mnt", "tmpfs", None, MS_NOSUID | MS_NODEV)


def enter_view():
    """Makes the view this process's root and lets go of the old one, so no command can reach the layer's disk."""
    os.mkdir(ROOT + "/mnt/old")
    check(libc.syscall(PIVOT_ROOT, ROOT.encode(), (ROOT + "/mnt/old").encode()), "pivot_root")
    os.chdir("/")
    check(libc.umount2(b"/mnt/old", MNT_DETACH), "detach the old root")
    os.rmdir("/mnt/old")


def limit_kernel():
    """Limits programs the kernel starts by itself to KEEP and sets LIMITS. Before the view, whose kernel settings
    are read-only."""
    keep = sum(1 << cap for cap in KEEP)
    settings = dict(LIMITS, **{f"kernel/usermodehelper/{name}": f"{keep & 0xFFFFFFFF} {keep >> 32}"
                               for name in ("bset", "inheritable")})
    for name, value in settings.items():
        with open(f"/proc/sys/{name}", "w") as limit:
            limit.write(value)


def drop_capabilities():
    """Drops every capability outside KEEP for the agent and all it starts."""
    keep = sum(1 << cap for cap in KEEP)
    with open("/proc/sys/kernel/cap_last_cap") as last:
        for cap in range(int(last.read()) + 1):
            if not keep >> cap & 1:
                check(libc.prctl(PR_CAPBSET_DROP, cap, 0, 0, 0), f"drop capability {cap}")
    check(libc.prctl(PR_CAP_AMBIENT, PR_CAP_AMBIENT_CLEAR_ALL, 0, 0, 0), "clear ambient capabilities")
    header = struct.pack("Ii", 0x20080522, 0)
    sets = struct.pack("6I", keep & 0xFFFFFFFF, keep & 0xFFFFFFFF, 0, keep >> 32, keep >> 32, 0)
    check(libc.capset(header, sets), "capset")


def send(conn, kind, payload=b""):
    conn.sendall(struct.pack(">cI", kind, len(payload)) + payload)


def read_exact(conn, size):
    data = b""
    while len(data) < size:
        chunk = conn.recv(size - len(data))
        if not chunk:
            return None
        data += chunk
    return data


def serve(conn):
    with conn:
        header = read_exact(conn, 5)
        if header is None:
            return
        kind, size = struct.unpack(">cI", header)
        body = read_exact(conn, size)
        if kind == b"P":
            send(conn, b"P")
            return
        if kind != b"R" or body is None:
            return
        request = json.loads(body)
        env = dict(DEFAULT_ENV, **dict(request["env"]))
        try:
            child = subprocess.Popen(request["argv"], cwd=request["cwd"], env=env, stdin=subprocess.DEVNULL,
                                     stdout=subprocess.PIPE, stderr=subprocess.PIPE, start_new_session=True)
        except OSError as error:
            send(conn, b"E", f"sandbox: {error}\n".encode())
            send(conn, b"X", json.dumps({"code": 127, "signal": None}).encode())
            return
        pump(conn, child)


def pump(conn, child):
    try:
        finished = relay(conn, child)
    finally:
        # Every way out kills the group, before the leader is reaped so its id cannot belong to another run yet.
        os.killpg(child.pid, signal.SIGKILL)
        code = child.wait()
    if finished:
        exit = {"code": code, "signal": None} if code >= 0 else {"code": None, "signal": -code}
        send(conn, b"X", json.dumps(exit).encode())


def relay(conn, child):
    """Forwards output until the child has exited and both pipes are closed. False means the host cancelled."""
    exited = os.pidfd_open(child.pid)
    with selectors.DefaultSelector() as streams:
        streams.register(child.stdout, selectors.EVENT_READ, b"O")
        streams.register(child.stderr, selectors.EVENT_READ, b"E")
        streams.register(exited, selectors.EVENT_READ, b"X")
        # Any byte or a hang-up from the host means cancel.
        streams.register(conn, selectors.EVENT_READ, None)
        waiting = 3
        try:
            while waiting:
                for key, _ in streams.select():
                    if key.data is None:
                        return False
                    chunk = os.read(key.fd, 65536) if key.data != b"X" else b""
                    if chunk:
                        send(conn, key.data, chunk)
                    else:
                        streams.unregister(key.fileobj)
                        waiting -= 1
        finally:
            os.close(exited)
    return True


def pipe(source, target):
    try:
        while data := source.recv(65536):
            target.sendall(data)
        target.shutdown(socket.SHUT_WR)
    except OSError:
        # One side broke: end both, so the other direction's thread does not wait forever.
        for end in (source, target):
            try:
                end.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass


def splice(conn, port):
    with conn, socket.socket(socket.AF_VSOCK, socket.SOCK_STREAM) as host:
        try:
            host.connect((socket.VMADDR_CID_HOST, port))
        except OSError:
            return
        back = threading.Thread(target=pipe, args=(host, conn), daemon=True)
        back.start()
        pipe(conn, host)
        back.join()


def forward(listener, port):
    """The guest has no network device: each connection to RELAY goes to the host's proxy, the only way out."""
    while True:
        conn, _ = listener.accept()
        threading.Thread(target=splice, args=(conn, port), daemon=True).start()


def start():
    """Everything done with full rights: the mounts, the switch into the view and the drop."""
    limit_kernel()
    layered = os.path.exists(LAYER_DEVICE)
    root = ROOT if layered else ""
    if layered:
        build_view()
    mount("tmpfs", root + "/tmp", "tmpfs", None, MS_NOSUID | MS_NODEV)
    mount("project", root + PROJECT, "virtiofs")
    for item in sys.argv[3:]:
        mount_read_only(item, root)
    if layered:
        enter_view()
    drop_capabilities()
    # Commands may not read this process's memory or reach its files through /proc.
    check(libc.prctl(PR_SET_DUMPABLE, 0, 0, 0, 0), "not dumpable")


def main():
    try:
        start()
    except BaseException as error:
        # A traceback imports modules, which after the switch come from the layer, so it is never printed here.
        os.write(2, f"agent: {type(error).__name__}: {error}\n".encode())
        os._exit(1)
    if sys.argv[2] != "0":
        # Bound before the agent answers, so the first command finds it.
        relay = socket.create_server(RELAY, backlog=128)
        threading.Thread(target=forward, args=(relay, int(sys.argv[2])), daemon=True).start()
    listener = socket.socket(socket.AF_VSOCK, socket.SOCK_STREAM)
    listener.bind((socket.VMADDR_CID_ANY, int(sys.argv[1])))
    listener.listen(128)
    while True:
        conn, (peer, _) = listener.accept()
        # The kernel sets the peer's address, so a command connecting from inside the guest cannot pass as the host.
        if peer != socket.VMADDR_CID_HOST:
            conn.close()
            continue
        threading.Thread(target=serve, args=(conn,), daemon=True).start()


main()
