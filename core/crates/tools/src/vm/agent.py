"""Guest agent: runs commands for the host over vsock, framed as wire.rs describes.
The host shares this file into the guest at boot, so the sandbox image stays as built.
Arguments: the vsock port to listen on, the host's proxy port or 0 with the network off, the `uid:gid` ordinary
commands run as, then the mounts."""

import array
import ctypes
import fcntl
import json
import os
import selectors
import select
import signal
import socket
import stat
import struct
import subprocess
import sys
import threading

PROJECT = "/mnt/project"
# The layer disk the host attaches, where it is mounted, and the view commands get: the read-only image with the layer
# on top. A Mac's guest has no overlayfs, so its layer is a whole clone of the image and is the view itself. Without a
# layer, commands run on the root disk.
LAYER_DEVICE, LAYER, ROOT = "/dev/vdb", "/mnt/layer", "/mnt/root"
# The devices a command may open. Not the disks, so no command can write the layer below its file system.
DEVICES = ("null", "zero", "full", "random", "urandom", "tty")
RELAY = ("127.0.0.1", 3128)
HOME, SHIMS = "/home/draggy", "/mnt/draggy/bin"
SYSTEM_PATH = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
# Project files belong to the host's user, not guest root, so git run as root needs safe.directory.
ROOT_ENV = {"PATH": f"{SHIMS}:{SYSTEM_PATH}", "HOME": "/root", "LANG": "C.UTF-8",
            "GIT_CONFIG_COUNT": "1", "GIT_CONFIG_KEY_0": "safe.directory", "GIT_CONFIG_VALUE_0": "*"}
# npm -g and pip --user install into the home folder, which the layer keeps. Debian's PEP 668 marker would refuse
# pip --user; a user install cannot change the system's packages.
USER_ENV = dict(ROOT_ENV, PATH=f"{HOME}/.local/bin:{SHIMS}:{SYSTEM_PATH}", HOME=HOME, USER="draggy", LOGNAME="draggy",
                NPM_CONFIG_PREFIX=f"{HOME}/.local", PIP_BREAK_SYSTEM_PACKAGES="1")
# sudo and su say where root comes from. For a root run, sudo runs the command and su is the real one.
SHIM = """#!/bin/sh
if [ "$(id -u)" = 0 ]; then
  [ "${0##*/}" = su ] && exec /usr/bin/su "$@"
  user=
  while [ $# -gt 0 ]; do case $1 in
    -u) user=$2; shift 2 ;;
    -E|-H|-n|-S|--preserve-env) shift ;;
    --) shift; break ;;
    -*) echo "sudo: $1 is not supported here; run the command without sudo" >&2; exit 1 ;;
    *) break ;;
  esac; done
  [ -n "$user" ] && exec setpriv --reuid="$user" --regid="$(id -g "$user")" --init-groups env "$@"
  exec env "$@"
fi
echo "${0##*/}: commands here run as an ordinary user, and ${0##*/} cannot give root. A root command needs the user's permission." >&2
exit 1
"""
libc = ctypes.CDLL(None, use_errno=True)
# Docker's default capabilities without MKNOD and NET_RAW: chown, file modes, setuid and binding low ports, but no
# mounting, raw devices, tracing or file handles, so a command cannot undo or reach under a read-only mount.
KEEP = (0, 1, 3, 4, 5, 6, 7, 8, 10, 18, 29, 31)
PR_CAPBSET_DROP, PR_CAP_AMBIENT, PR_CAP_AMBIENT_CLEAR_ALL, PR_SET_DUMPABLE, PR_SET_NO_NEW_PRIVS = 24, 47, 4, 4, 38
PR_SET_CHILD_SUBREAPER = 36
MS_RDONLY, MS_NOSUID, MS_NODEV, MS_NOEXEC, MS_REMOUNT, MS_BIND, MS_REC, MS_PRIVATE = 1, 2, 4, 8, 32, 4096, 16384, 1 << 18
MNT_DETACH, CLONE_NEWNS, CLONE_NEWPID = 2, 0x20000, 0x20000000
SHARE = MS_NOSUID | MS_NODEV
# Kernel settings a command has no need to change, read-only in the view as container runtimes make them. Writable,
# they would let a command set what the kernel starts by itself, outside the view, where the disks are.
READ_ONLY_PROC = ("sys", "sysrq-trigger", "irq", "bus", "fs")
# No user namespace, unprivileged BPF or kernel addresses: attack surface no command needs. The fs ones, as
# distributions set them, stop root from writing through a link or file an ordinary command left in /tmp.
LIMITS = {"user/max_user_namespaces": "0", "kernel/unprivileged_bpf_disabled": "1", "kernel/kptr_restrict": "1",
          "fs/protected_symlinks": "1", "fs/protected_hardlinks": "1", "fs/protected_fifos": "2",
          "fs/protected_regular": "2"}
FITRIM = 0xC0185879
USER = tuple(int(part) for part in sys.argv[3].split(":"))
HELPER, HELPER_LOCK = None, threading.Lock()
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
        mount(source, root + target, "virtiofs", flags=MS_RDONLY | SHARE)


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
    if os.path.isdir(LAYER + "/usr"):
        mount(LAYER, ROOT, None, flags=MS_BIND)
    else:
        for name in ("upper", "work"):
            os.makedirs(f"{LAYER}/{name}", exist_ok=True)
        mount("overlay", ROOT, "overlay", f"lowerdir=/,upperdir={LAYER}/upper,workdir={LAYER}/work",
              MS_NOSUID | MS_NODEV)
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
    mount("tmpfs", ROOT + "/mnt", "tmpfs", "mode=755", MS_NOSUID | MS_NODEV)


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
    # No set-id file or file capability can raise what this process starts.
    check(libc.prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0), "no new privileges")


def shims(root):
    """sudo and su that explain the root request, in a read-only tmpfs of their own that no command can change."""
    mount("tmpfs", root + "/mnt/draggy", "tmpfs", "mode=755", SHARE)
    os.mkdir(root + SHIMS)
    for name in ("sudo", "su"):
        with open(f"{root}{SHIMS}/{name}", "w") as shim:
            shim.write(SHIM)
        os.chmod(f"{root}{SHIMS}/{name}", 0o755)
    mount("none", root + "/mnt/draggy", None, flags=MS_REMOUNT | MS_RDONLY | SHARE)


def make_user(uid, gid):
    """The user's passwd and group lines and home folder, made once and kept in the layer. Appended only, never
    through a link; if a root command broke the files, commands still run as `uid`, without a name."""
    for path, number, line in (("/etc/passwd", uid, f"draggy:x:{uid}:{gid}::{HOME}:/bin/bash\n"),
                               ("/etc/group", gid, f"draggy:x:{gid}:\n")):
        try:
            fd = os.open(path, os.O_RDWR | os.O_APPEND | os.O_NOFOLLOW | os.O_NONBLOCK)
        except OSError:
            continue
        try:
            if stat.S_ISREG(os.fstat(fd).st_mode):
                text = b""
                while chunk := os.read(fd, 65536):
                    text += chunk
                ids = {entry.split(b":")[2] for entry in text.splitlines() if entry.count(b":") >= 2}
                if str(number).encode() not in ids:
                    os.write(fd, (b"" if text.endswith(b"\n") or not text else b"\n") + line.encode())
        except OSError:
            pass
        finally:
            os.close(fd)
    try:
        os.mkdir(HOME, 0o700)
    except OSError:
        pass
    # Every boot, as the host's uid may change; a link left there gets the owner, not what it points to.
    try:
        os.chown(HOME, uid, gid, follow_symlinks=False)
    except OSError:
        pass


def start_helper():
    """Forks the process that starts root runs: full rights, in the view, before the drop. It runs only this file's
    code, and nothing in the guest can reach its socket. Returns the agent's end."""
    agent_end, helper_end = socket.socketpair(socket.AF_UNIX, socket.SOCK_STREAM)
    if os.fork():
        helper_end.close()
        return agent_end
    agent_end.close()
    # Each run's first process comes back to this one when its parent exits, and the kernel reaps them all.
    check(libc.prctl(PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0), "subreaper")
    signal.signal(signal.SIGCHLD, signal.SIG_IGN)
    while True:
        try:
            header, fds, _, _ = socket.recv_fds(helper_end, 4, 4, socket.MSG_CMSG_CLOEXEC)
            body = read_exact(helper_end, struct.unpack(">I", header)[0]) if len(header) == 4 else None
        except (OSError, struct.error):
            os._exit(1)
        if body is None or len(fds) != 4:
            os._exit(0)
        # recv_fds ignores MSG_CMSG_CLOEXEC, and a root command must not get the status or cancel pipe.
        for fd in fds:
            os.set_inheritable(fd, False)
        try:
            if os.fork() == 0:
                run_root(body, *fds)
        except OSError as error:
            failed(error, *fds[1:3])
        for fd in fds:
            os.close(fd)


def failed(error, err, status):
    os.write(err, f"sandbox: {error}\n".encode())
    os.write(status, b"127")


def run_root(body, out, err, status, cancel):
    """One root run. It gets a PID namespace of its own, whose first process starts the command, reports its exit and
    then exits, and the kernel kills whatever else the run left: no root process outlives it. Its own /proc, in a
    mount namespace of its own, shows that namespace's processes."""
    try:
        request = json.loads(body)
        check(libc.unshare(CLONE_NEWPID | CLONE_NEWNS), "unshare")
        if os.fork():
            os._exit(0)
        signal.signal(signal.SIGCHLD, signal.SIG_DFL)
        mount("none", "/", None, flags=MS_REC | MS_PRIVATE)
        # Read-only where the view's /proc is, which a boot without a layer leaves as it is.
        locked = [name for name in READ_ONLY_PROC if os.path.exists(f"/proc/{name}")
                  and os.statvfs(f"/proc/{name}").f_flag & os.ST_RDONLY]
        mount("proc", "/proc", "proc", None, SHARE)
        for name in locked:
            read_only(f"/proc/{name}")
        drop_capabilities()
        for name in ("SIGPIPE", "SIGXFSZ"):
            signal.signal(getattr(signal, name), signal.SIG_DFL)
        command = os.fork()
        if command == 0:
            try:
                os.setsid()
                os.dup2(os.open("/dev/null", os.O_RDONLY), 0)
                os.dup2(out, 1)
                os.dup2(err, 2)
                os.chdir(request["cwd"])
                os.execvpe(request["argv"][0], request["argv"], request["env"])
            except BaseException as error:
                os.write(err, f"sandbox: {error}\n".encode())
            os._exit(127)
        exited, code = os.pidfd_open(command), None
        # Orphans of the run come to this process, which reaps them while it waits.
        while code is None:
            ready = select.select([exited, cancel], [], [], 1)[0]
            try:
                while (pid := os.waitpid(-1, os.WNOHANG))[0]:
                    code = os.waitstatus_to_exitcode(pid[1]) if pid[0] == command else code
            except ChildProcessError:
                pass
            if cancel in ready and code is None:
                os._exit(0)
        os.write(status, str(code).encode())
    except BaseException as error:
        failed(error, err, status)
    os._exit(0)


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
        try:
            code = root(conn, request) if request.get("root") else ordinary(conn, request)
        except OSError as error:
            send(conn, b"E", f"sandbox: {error}\n".encode())
            code = 127
        if code is not None:
            exit = {"code": code, "signal": None} if code >= 0 else {"code": None, "signal": -code}
            send(conn, b"X", json.dumps(exit).encode())


def ordinary(conn, request):
    """Runs the request as the user. Returns its exit code, minus the signal that killed it, or None if cancelled."""
    child = subprocess.Popen(request["argv"], cwd=request["cwd"], env=dict(USER_ENV, **dict(request["env"])),
                             stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                             start_new_session=True, user=USER[0], group=USER[1], extra_groups=[])
    exited = os.pidfd_open(child.pid)
    try:
        finished = relay(conn, child.stdout.fileno(), child.stderr.fileno(), exited)
    finally:
        os.close(exited)
        # Every way out kills the group, before the leader is reaped so its id cannot belong to another run yet.
        os.killpg(child.pid, signal.SIGKILL)
        code = child.wait()
        child.stdout.close()
        child.stderr.close()
    return code if finished else None


def root(conn, request):
    """Runs the request through the helper, as root. Closing the cancel pipe ends the run's PID namespace."""
    ours, theirs = zip(*(os.pipe() for _ in range(3)))
    cancel, cancel_end = os.pipe()
    try:
        try:
            body = json.dumps({"argv": request["argv"], "cwd": request["cwd"],
                               "env": dict(ROOT_ENV, **dict(request["env"]))}).encode()
            with HELPER_LOCK:
                socket.send_fds(HELPER, [struct.pack(">I", len(body)) + body], [*theirs, cancel])
        finally:
            for fd in (*theirs, cancel):
                os.close(fd)
        finished = relay(conn, *ours)
        status = os.read(ours[2], 64) if finished else b""
    finally:
        for fd in (*ours, cancel_end):
            os.close(fd)
    if not finished:
        return None
    # No status: the run's first process was killed, which took the command with it.
    return int(status) if status else -signal.SIGKILL


def relay(conn, out, err, end):
    """Forwards output until `end` is ready and both pipes are closed. False means the host cancelled."""
    with selectors.DefaultSelector() as streams:
        streams.register(out, selectors.EVENT_READ, b"O")
        streams.register(err, selectors.EVENT_READ, b"E")
        streams.register(end, selectors.EVENT_READ, b"X")
        # Any byte or a hang-up from the host means cancel.
        streams.register(conn, selectors.EVENT_READ, None)
        waiting = 3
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
    """Everything done with full rights: the mounts, the switch into the view, the root helper and the drop."""
    global HELPER
    if USER[0] == 0:
        raise ValueError("commands may not run as uid 0")
    limit_kernel()
    layered = os.path.exists(LAYER_DEVICE)
    root = ROOT if layered else ""
    if layered:
        build_view()
    mount("tmpfs", root + "/tmp", "tmpfs", None, SHARE)
    mount("project", root + PROJECT, "virtiofs", None, SHARE)
    for item in sys.argv[4:]:
        mount_read_only(item, root)
    shims(root)
    if layered:
        enter_view()
    # From here every module this process or the helper would load comes from the view, so none is loaded.
    sys.meta_path.clear()
    # Commands may not read this process's memory or reach its files through /proc.
    check(libc.prctl(PR_SET_DUMPABLE, 0, 0, 0, 0), "not dumpable")
    HELPER = start_helper()
    drop_capabilities()


def main():
    try:
        start()
        make_user(*USER)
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
