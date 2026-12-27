import os, pathlib, signal, subprocess, tempfile, time
out = pathlib.Path("out"); out.mkdir()
log = open(out / "result.txt", "w")
def say(*words):
    print(*words, flush=True); print(*words, file=log, flush=True)
real = os.environ["HOME"]
def run(name, args, env, limit=25, **more):
    start = time.time()
    p = subprocess.Popen(args, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, start_new_session=True, **more)
    try:
        text, _ = p.communicate(timeout=limit); end = f"exit {p.returncode}"
    except subprocess.TimeoutExpired:
        subprocess.run(["screencapture", "-x", str(out / f"{name}.png")])
        end = "HUNG, stopped"
        say("   children:", subprocess.run("ps -axo pid,args | grep -E 'security|SecurityAgent' | grep -v grep | cut -c1-160", shell=True, capture_output=True, text=True).stdout.strip())
        os.killpg(p.pid, signal.SIGKILL); text, _ = p.communicate()
        subprocess.run("killall security SecurityAgent", shell=True, capture_output=True)
    say(f"{name}: {end} after {time.time()-start:.1f} s: {text.strip()[-300:]!r}")
def entries():
    text = subprocess.run(["security", "dump-keychain"], capture_output=True, text=True).stdout
    return sorted({line.strip() for line in text.splitlines() if '"svce"' in line and ("laude" in line or "probe" in line)})
def private(link):
    home = pathlib.Path(tempfile.mkdtemp(prefix="home-"))
    if link:
        (home / "Library").mkdir(); (home / "Library/Keychains").symlink_to(pathlib.Path(real) / "Library/Keychains")
    return str(home)
claude = str(pathlib.Path("claude").resolve())
for name, home, config in [("own-home", real, private(False)), ("private-home", private(False), None), ("private-home-linked", private(True), None)]:
    config = config or home
    say(f"\n== {name}")
    env = {"PATH": os.environ["PATH"], "TMPDIR": os.environ["TMPDIR"], "HOME": home}
    run(f"{name}-keychains", ["security", "list-keychains"], env)
    run(f"{name}-security", ["security", "add-generic-password", "-U", "-a", "nobody", "-s", f"probe-{name}", "-w", "made-up"], env)
    env |= {"CLAUDE_CONFIG_DIR": config, "MCP_CLIENT_SECRET": "made-up", "DISABLE_AUTOUPDATER": "1", "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1"}
    run(f"{name}-claude", [claude, "mcp", "add", "--scope", "user", "--transport", "http", "--client-id", "nobody", "--client-secret", "--callback-port", "8765", "made-up", "https://example.com/mcp"], env, 60, cwd=config)
    run(f"{name}-claude-status", [claude, "auth", "status"], env, 60, cwd=config)
    say("   files:", sorted(str(p.relative_to(config)) for p in pathlib.Path(config).rglob("*") if p.is_file() and "Keychains" not in str(p))[:20])
    say("   in the keychain:", entries())
