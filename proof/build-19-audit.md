# Build 19 readiness audit (2026-12-02)

Audited `upstream/main` at `fbc2be4`, then rechecked at `bf79cff` after #327 and #330 merged. Labels: **M** measured (I read the code or ran it), **I** inferred, **G** guess. Notes draft: branch `release-notes-19` on the fork, file `RELEASE-NOTES-BUILD-X.md`.

## Blockers

| What | Why it blocks | How found | Smallest fix | Who |
|---|---|---|---|---|
| `main` has no green CI run at its head | RELEASING step 1 says main must be green on all three systems. The last full green CI on main is `5fb5344` (#323). The 14 merges after it, among them #320, #322, #316, #327 and #330, have only cancelled runs on main. CI for `bf79cff` was still in progress. | M: `gh run list -w ci.yml --branch main` | Let CI at the release commit finish green on Windows, macOS and Linux, or run lincheck and wincheck on it | Us (lincheck, wincheck), the maintainer (GitHub CI) |
| The installers are never built before the release run | No CI job runs `tauri build`. The new NSIS hooks (`app/src-tauri/nsis/hooks.nsi`, wired in `tauri.conf.json`) have never gone through makensis. The Linux bundle with the launcher and libkrun has never been packed either. A mistake fails the release run itself. | M: ci.yml has no `tauri build` step | The Release dry run (`-f dry_run=true`) on the candidate commit, then install the artifacts by hand | The maintainer (only he can dispatch) |

The database blocker from #320 is fixed. On `fbc2be4`, any failure to open `draggy.db` (a lock, a refused write) set the file aside as `.corrupt-<time>` and started an empty one (M, `core/crates/storage/src/lib.rs` open). #327 (`3973578`) now sets it aside only when SQLite says it is damaged and returns every other error with the file left in place (M).

## Should fix before release

1. **Windows update path: decide.** A build 18 user who updates gets a silent install. The WSL step in `hooks.nsi` is skipped on updates (M, hooks.nsi:13-19, from the helper's read). The app has no button that installs WSL: only the CLI calls `Setup::install_wsl` (M). So the sandbox status is `needsWsl`, `commandSandbox()` returns `none` (M, `app/src/app/sandbox.ts:100`), and every command asks first, Turbo included (M, `agentLoop.ts` runCheckedTool). In build 18, Turbo ran commands in the AppContainer without asking. The notice says to run the installer again. Options: a "Set up WSL" button that calls `install_wsl` after a confirm, or accept it and keep the line in the notes. The maintainer decides.
2. **Windows docs describe the old sandbox.** `security.md:33`, `permissions.md:28-30` and `troubleshooting.md:33` (all four languages) say Ask and Accept edits make the folder read only with no network, and that Turbo allows writes and network. On main, Windows commands go to the WSL container (M, `ipc/commands.rs:123-147`). The folder is writable in every mode and the network follows "Network in the sandbox" (M). The Linux paragraph is already right. This is a docs PR we can open.
3. **#316 follow ups the author promised, not yet in a PR** (from the PR thread): answering No at the UAC prompt drops the installer window behind Explorer (3 of 3 runs), so the "not set up" message goes unseen; a WSL console window stays up for about 45 s; the resume marker is not removed when the image already exists; the Windows notice says "sandbox VM" for a WSL container. Us.
4. **Four bugs listed on #278 without a fix PR**: an MCP sign-in failure shows nothing; some error messages stay in English; Windows sandbox failure reasons do not reach the app; two error codes are never shown. Us.
5. **Linux packages do not depend on `zstd`.** The disk is unpacked with `zstd` from PATH (M, `core/crates/tools/src/vm/linux.rs:113,135`). Without it the status is `NoZstd` and every command asks. `tauri.linux.conf.json` declares no deb or rpm dependencies (M). Fix: add `zstd` to `bundle.linux.deb.depends` and `bundle.linux.rpm.depends`. Most desktops ship zstd already (I). Us.
6. **The CLI docs page has no way to get the CLI.** `docs/cli.md` documents `draggy run`, `draggy acp` and `draggy sandbox`, but the release packs no `draggy` binary (M: no CLI in `externalBin`, resources or release.yml), and the page does not say to build it. Either say "build from source" on the page or ship it. I left the CLI out of the notes. Us for the docs.
7. **Release day docs**: a Build 19 section in `docs/<lang>/changelog.md` in four languages. RELEASING asks for this on release day. Us (draft from the notes).
8. **Windows CI git tests are flaky.** Three tests in `ipc::git::ops::tests` (`branches_and_checkout`, `diff_skips_files_the_guard_refuses`, `diff_one_file_and_subfolder_scope`) failed in run 46951086714 on #325 at `ops.rs:870`: `git init -q -b main .` exited non zero with empty stderr (M, log). The next run on the same PR passed (M). The cause is unknown. A guess: the runner's git or PATH picked something else, as #328 found for bash (G). Worth one wincheck loop of `--only test` to see whether it reproduces.

## Fine

- **Pinned downloads (M, each file downloaded, hashed, deleted).** All match their pins and are live:
  - Sandbox image tarball and ext4 disk, amd64 and arm64 (`sandbox-image-20261130T000000Z`).
  - libkrun amd64, arm64 and source, plus the libkrun kernel source tarball (`sandbox-krun-1.19.8-5.6.4`).
  - node v26.12.1: win-x64 `node.exe`, linux-x64, darwin arm64 and x64.
  - ffmpeg and ffprobe 9.0.2 for Linux x64 and macOS x64 and arm64.
  - The Gyan zip for Windows (the two exes inside match).
  - Python 3.12.8 embeddable for Windows.
- **macOS kernel and initramfs: not published, and not needed for 19.** `sandbox-vz-20261130T000000Z-1/Image` and `initramfs.cpio.gz` return 404. `sandbox-vz.yml` has never run on main. Only `scripts/sandbox-vz/build.sh` and that workflow read `sandbox-vz-pin.json` (M). On macOS the app's VM path is compiled out, the sandbox status is `none` (M, `terminals/vm.rs:331-338`), and commands still use `sandbox-exec` as in build 18 (M, `tools/src/sandbox.rs:69`). #322's VM is reachable only from the launcher and tests (M). The pin becomes a blocker for the build that wires the macOS VM into the app. That build also needs the launcher bundled on macOS and signed with `vz.entitlements`. Today the release signs ad hoc with no entitlements (M, release.yml `codesign --force --deep --sign -`).
- **Packaging (M).**
  - Linux: release.yml builds `app/sandbox`. `fetch-sidecars-unix.sh linux` fetches and checks libkrun amd64. `stage-sidecars-linux.sh` unpacks it. `tauri.linux.conf.json` bundles `sandbox/draggy-sandbox` and `sandbox/krun/`. Tauri merges the platform config before the `--config` files (I, Tauri 2 behaviour). `tauri.release.unix.conf.json` only removes the Windows launcher and Python.
  - Windows: `stage-sidecars.ps1` builds `draggy-sandbox.exe`, and the base config wires `installerHooks`. The image is downloaded at run time, not bundled.
  - All three: the node, ffmpeg and ffprobe sidecars are unchanged since build 18.
- **Chats from build 18 (M, by reading; no real upgrade run yet).** Build 18 chose the storage backend before the bridge existed, so built apps saved chats in localStorage (M, b-18 `storage.ts:221`). On first launch, build 19's `migrateFromLocalStorage` reads them. It writes into the database every chat the database lacks or holds an older copy of. It removes the localStorage key only when every chat due was written (M, `storage.ts` `sessionsToMerge`). If the database cannot be read, localStorage is kept, the error is logged and a toast says chats could not be loaded. Nothing is deleted on a guess. One thing is not checked: whether the bridge is always ready by the time this effect runs. #320's tests cover it (I).
- **Settings (M, helper's read, spot checked).** No key was renamed or reset. Text size moved to pixels in #330, and build 18's `sm`, `base` and `lg` become 11, 13 and 16, with a test (M). Child runs per turn did not exist in build 18, so build 18 users get "no limit". Permission modes are unchanged. The Research tab is gone, but its options remain on the Web page.
- **Updater feed (M, helper).** Endpoints, pubkey, feed shape and platform keys are unchanged since b-18. Only the Windows file name changed, to `draggy_3.0.N_setup.exe`, and the feed carries the full URL. 3.0.19 > 3.0.18.
- **First launch after update.** There is no new onboarding or "what's new" screen. On Linux a line above the Code composer offers to set up the sandbox, and the confirm dialog gives the size; nothing downloads unasked (M). Project hooks run only after trust (M).
- **Version.** The release sets `3.0.N` from the next `b-N` tag, so this is 3.0.19 as "build 19" (M, release.yml). The development version is `3.0.0` in `app/package.json` and `app/src-tauri/Cargo.toml` (M). The docs changelog already says build 19's Windows installer is `draggy_3.0.19_setup.exe` (M, changelog.md:149). No page says "coming" for something that ships in 19 (M, grep).
- **Decisions already recorded.** The VM folder is writable in every mode on Linux (docs say so). Ask and Accept edits still auto-allow commands the parser judges read-only, now on a writable mount (M, `permissions.ts:325`). This matches the docs and FAQ, but it is a design point the maintainer may want to look at once.

## Pre-existing, one line each

- The large-model engine downloads from `github.com/colibri-ai/colibri`, which returns 404 for the repo and for `v2.0.0/SHA256SUMS.txt` (M). The engine code has not changed since b-18, so build 18 has the same problem (I).
- `ffmpeg-pin.json` still carries "Dev only: the Gyan full build is GPLv3. Swap in an LGPL build before release". Build 18 shipped it the same way (M).

## Not checked

- No build, no install, no upgrade run on any system. Section 4 of the plan covers that.
- macOS: nothing was run. The macOS CI jobs on recent PRs were mostly cancelled. Since #322 merged, two PR runs passed macOS, and `sandbox-macos.yml` passed at `de1dbc5` (M).
- The image engine (sd.cpp) archives were not downloaded. They have not changed since b-18.
- `hooks.nsi` behaviour under `/S /UPDATE` comes from the helper reading the template variables. It is not proven by a run (I).
