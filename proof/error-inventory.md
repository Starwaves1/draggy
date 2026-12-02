# Error inventory for the error reference (issue #278)

Read against `origin/error-reference-to-docs` at `64d0d08` (PR #333, the head of the PR on 2026-12-02). The reference there has 37 entries.

This is research only. No entry is written yet. The proposed entries below are English one-liners for review.

## How this was made

Six extraction passes, one per area (renderer, Tauri shell, CLI/API/ACP, sandbox and installer, engines and models, core libraries), each listing every failure message with its key, text, where it is raised and where it is shown. A script then sorted the 1,301 rows into groups and proposed entries with ordered rules. I checked the rules against the rows they caught and fixed the misses I found. The row-level table is at the end.

Counts are rows, not unique strings. A few messages appear twice, once as a translation key in the app and once as the Rust value behind it (for example `sandboxUnavailableNoZstd` and `Unavailable::NoZstd`). The duplication is about 1 percent.

## How a failure reaches a person

There are few roads, and the test has to cover each one:

1. **Chat turn.** `engineFailure()` maps engine and provider failures by `kind` (BY_KIND) or by llama.cpp text (BY_TEXT) to a translated line with a link. Anything else goes through `classifyTurnError` to one of six `errorKind*` lines, or is shown raw as markdown (`AssistantTurn.tsx:466`).
2. **Image card.** `imageFailure()` maps image codes (IMAGE_ERRORS). Only `tools/image.ts:126` calls it.
3. **Notices.** The sandbox notice (`SandboxNotice.tsx`), task notices, the hook notice, the crash notice.
4. **Settings and panels.** About 30 places show backend text as it came: `setError(err.message)`, `{result.error}`. Every IPC failure rejects as `Error(message)` (`platform/bridge.ts:13`), so the Rust text reaches the screen untranslated.
5. **Startup screen and error boundary.** Raw `Error.message`.
6. **Terminal.** The CLI prints errors to stderr and exits 0, 1, 2, 3, 4, 5 or 130. ACP answers JSON-RPC errors to the editor. The local API answers HTTP errors to the calling program.
7. **Model.** Tool failures go back to the model as text. The tool card shows them to the user too, folded.

The installer shows nothing of its own: `hooks.nsi` only kills the running app and runs the old Electron uninstaller, and no Linux package has a postinstall script. WSL is installed by `draggy sandbox install`, not by the installer; its messages are in the sandbox group.

## Counts

| Area | (a) linked | (a') entry exists, not linked | (b) needs an entry | (b-x) shown, no entry needed | (c) model only | (d) internal or unseen | Rows |
|---|---|---|---|---|---|---|---|
| App renderer | 86 | 22 | 158 | 88 | 30 | 6 | 390 |
| App shell (Tauri) | 0 | 23 | 143 | 50 | 56 | 84 | 356 |
| Core libraries | 12 | 11 | 33 | 0 | 15 | 31 | 102 |
| CLI, API, ACP | 0 | 5 | 50 | 59 | 21 | 16 | 151 |
| Engines, models, images | 28 | 14 | 58 | 10 | 1 | 67 | 178 |
| Sandbox, launcher, installer | 0 | 0 | 48 | 0 | 47 | 29 | 124 |
| **All** | 126 | 75 | 490 | 207 | 170 | 233 | 1301 |

(a) has a link to an existing entry today. (a') is a user-visible message whose cause already has an entry, but the message does not link to it (for example `errorKindMemory` and `out-of-memory`). (b) is user-visible with no entry. (b-x) is user-visible, but I propose recording it as "no entry" with a reason (status labels, input checks that name their own fix). That split is a call for Lucki: if he wants literally every visible message to have an entry, (b-x) adds about 6 more umbrella entries, listed below. (c) is seen only by the model. (d) is never shown, only logged, or should not happen.

## Findings worth fixing on their own

These came out of the inventory. None is fixed here.

- **MCP sign-in failures are silent.** `RemoteServers.tsx:75` `act()` awaits `api.signIn(id)` and ignores the `{success:false, error}` answer, so a refused or timed-out sign-in shows nothing.
- **Image setup failures never get their link.** `imageFailure()` is called only for picture jobs. Setup kinds (`missing-library`, `unsupported-cpu`, `download-failed`, `unsupported-platform`) and `E_MODEL_HASH` are logged or shown raw, so `image-engine-unsupported-cpu` and `image-model-damaged` are reachable only through a picture job.
- **`E_LOAD_TIMEOUT` is mapped but never raised.** `engineErrors.ts:132`; nothing in Rust emits it.
- **`account-access-denied`** is a provider `ErrorKind` (`providers/src/types.rs:277`) with no constructor, no BY_KIND entry and no text.
- **Windows sandbox reasons do not reach the app.** `NoWsl`, `WslOld`, `NoVirtualization`, `RestartPending` have no translation key; the app's sandbox status returns `none` off Linux, so only the CLI shows them.
- **The large-model IPC has no caller.** `largemodel:plan` and `largemodel:download` refusals (`usb-drive`, `no-space`, `ram-floor`) are never shown.
- **A fixed English fallback.** `agent/taskManager.ts:872` falls back to "Error generating response." and `AssistantTurn.tsx:466` renders it untranslated. Several other English literals reach the screen: `useChatSession.ts:103` "Could not read file", the `autoMemory.ts` validation lines, mermaid errors, the voice worker errors.

## Proposed new entries

42 entries after grouping. With the 37 existing ones, the page would have 79, in 12 sections. P1 marks the ones I expect people to meet most, as a suggested order.

| Section | Slug | Title | Cause | Fix | Pri | Msgs | Example keys |
|---|---|---|---|---|---|---|---|
| App | `unexpected-error` | Something went wrong | A failure Draggy has no specific entry for. The message is shown as the code or the system wrote it. | Copy the error details, open the logs, and report it on GitHub with both. | P1 | 73 | `importFailed`, `compactFailed`, `diagLoadFailed`, `diagExportFailed` |
| App | `startup-failed` | Draggy could not start | A startup step failed: the data folder, the database or a migration could not be read or written. | Restart Draggy. If it repeats, check free space and the data folder's permissions, then report it with the logs. | P1 | 11 | `startupFailed`, `initializationFailed`, `boot-key:(non-BootError)`, `display:StartupScreen.tsx#message` |
| App | `update-failed` | The update did not finish | The updater could not check, download or install the new version. | Draggy tries again at the next launch. To update now, download the installer from the website. | P2 | 6 | `splashFailed`, `updateCheckFailed`, `splash-phase:failed`, `splash:failed-phase` |
| App | `save-failed` | Draggy could not save | Writing a conversation, note, skill or setting failed: the disk is full, the folder is read-only, or the database is busy. | Free some space, check the data folder's permissions, then try again. | P2 | 15 | `memorySaveFailed`, `undoFailed`, `skillSaveFailed`, `literal:useSessions#save` |
| Downloads and disk | `folder-not-writable` | Draggy cannot write to its folder | The operating system or a security program refused a write to the data or models folder. | Allow Draggy in the security program (on Windows, Controlled folder access), or fix the folder's permissions. | P1 | 6 | `downloadErrorAccess`, `download-text:os error 5\|access is denied\|perm`, `helper:key_file.rs::read_or_create_secret`, `ipc:run-code` |
| Downloads and disk | `disk-full` | Not enough disk space | The drive that holds models, the image engine or the sandbox has too little free space. | Free some space, or choose a smaller model, then try again. | P1 | 6 | `downloadErrorDiskFull`, `onbNotEnoughDisk`, `onbNoOptionFits`, `notEnoughSpace` |
| Downloads and disk | `offline` | Draggy cannot reach the internet | Hugging Face, the engine release server or a web page did not answer. | Check the connection. A firewall, proxy or VPN can block Draggy while the browser still works. | P1 | 20 | `browserLoadFailed`, `onbOffline`, `browserOffline`, `noInternetConnection` |
| Downloads and disk | `download-failed` | A download did not finish | The server answered with an error, the connection dropped or stalled, or the file arrived shorter than announced. | Try again. Downloads resume where they stopped. | P1 | 28 | `downloadFailed`, `download-text:(no match)`, `boot-key:downloadFailed`, `literal:llama#remove` |
| Downloads and disk | `download-damaged` | A downloaded file did not match its checksum | The file changed on the way, so Draggy deleted it. A proxy or antivirus that inspects HTTPS is the usual cause. | Try again. If it repeats, exclude the download host from HTTPS inspection. | P2 | 3 | `downloadErrorChecksum`, `download-text:checksum mismatch`, `setup:fetch_checked#sha256` |
| Downloads and disk | `address-blocked` | Draggy blocked a download address | The address, or a redirect it led to, is outside the hosts Draggy is allowed to download from. | Download from Hugging Face instead. If the address should be allowed, report it. | P2 | 5 | `downloadErrorRefused`, `download-text:refused by outbound security polic`, `DownloadError::Refused`, `DownloadError::RedirectRefused` |
| Downloads and disk | `model-not-found` | Hugging Face has no model by that name | The repository name is wrong, private, or gated behind a license Draggy cannot accept for you. | Check the name on huggingface.co, or pick a public model. | P2 | 4 | `literal:llama#hf-not-found`, `ipc:largemodel:plan#invalid-repo`, `ipc:largemodel:plan#hf-http`, `ipc:largemodel:plan#hf-unreadable` |
| Engines | `engine-install-failed` | An engine could not be installed | Downloading or unpacking llama.cpp, colibri or the image engine failed, or no build exists for this system. | Try again from Settings, under Models. If it repeats, reinstall Draggy. | P2 | 16 | `imageErrorEngineDownload`, `image-code:download-failed`, `ipc:gguf:setup-engine`, `ipc:colibri:install+colibri:start` |
| Engines | `image-setup-missing` | The image engine or image model is not installed | Pictures need the image engine and an image model, and one of them is missing or not published for this system. | Install both in Settings, under Models. | P2 | 8 | `imageErrorNoEngine`, `imageErrorUnsupportedPlatform`, `imageErrorNoModel`, `image-code:E_ENGINE_MISSING` |
| Providers | `provider-no-key` | No API key for this provider | The provider needs a key and none is saved. The CLI also cannot use plan sign-ins, which only the app can do. | Add the key in Settings, under Providers. In the CLI, set DRAGGY_API_KEY or the provider's key variable. | P1 | 6 | `cli:model#unknown-provider`, `cli:model#signs-in`, `cli:model#no-address`, `cli:model#no-api-key` |
| Providers | `keystore-unavailable` | Draggy cannot store keys on this computer | The system keystore is missing or locked (on Linux, no Secret Service), or Draggy's key file cannot be read. | On Linux, install and unlock GNOME Keyring or KWallet. Elsewhere, check the data folder's permissions. | P1 | 10 | `noKeystoreProviders`, `providerChangeFailed`, `helper:key_file.rs::read_or_create_secret`, `helper:key_file.rs::machine_id` |
| Providers | `spending-limit-reached` | Your spending limit is reached | The cost of this period passed the limit you set, so the reply was not sent. | Raise or remove the limit in Settings. | P2 | 3 | `errorKindBudget`, `turn-error-kind:budget`, `provider:turn-error-kind` |
| Sandbox | `sandbox-virtualization-off` | Virtualization is turned off | The processor's virtualization is off, so /dev/kvm is missing (Linux) or WSL cannot start its VM (Windows). | Turn on virtualization (Intel VT-x or AMD-V) in the firmware settings. On Windows, also turn on Virtual Machine Platform. | P1 | 6 | `sandboxUnavailableNoKvm`, `sandbox-reason:noKvm`, `print:sandbox::Unavailable#no-kvm`, `print:sandbox::Unavailable#no-virt` |
| Sandbox | `sandbox-kvm-permission` | Your user cannot use KVM | /dev/kvm exists but your user is not allowed to open it. | Add yourself to the kvm group, then sign out and in again. | P1 | 4 | `sandboxUnavailableKvmDenied`, `sandbox-reason:kvmDenied`, `print:sandbox::Unavailable#kvm-denied` |
| Sandbox | `sandbox-needs-wsl` | The sandbox needs WSL | WSL is missing, too old for containers, waiting for a restart, or its installer was declined or failed. | Run draggy sandbox install and accept the administrator prompt, then restart Windows if asked. | P1 | 13 | `cli:sandbox#needs-wsl`, `print:sandbox::Unavailable#no-wsl`, `print:sandbox::Unavailable#wsl-old`, `print:sandbox::Unavailable#restart-pending` |
| Sandbox | `sandbox-not-installed` | The sandbox is not set up yet | The VM image is not downloaded, or a part it needs (launcher, libkrun, zstd) is missing. | Download it from the notice. Install zstd if asked. If the launcher or libkrun is missing, reinstall Draggy. | P1 | 19 | `sandboxMissing`, `sandboxUnavailableNoLauncher`, `sandboxUnavailableNoLibkrun`, `sandboxUnavailableNoZstd` |
| Sandbox | `sandbox-unsupported-system` | The sandbox does not run on this computer | The processor or operating system has no sandbox build yet. | Nothing to fix. Commands ask before they run instead. | P2 | 4 | `sandboxUnavailableArch`, `sandbox-reason:arch`, `print:sandbox::Unavailable#arch` |
| Sandbox | `sandbox-setup-failed` | The sandbox could not be set up | Downloading, checking or unpacking the VM image failed. | Check free space and the connection, then try again. | P2 | 7 | `sandboxSetupFailed`, `display:chat/SandboxNotice.tsx#install-failure`, `linux:install#unpack`, `linux:run_tool#spawn` |
| Sandbox | `sandbox-did-not-start` | The sandbox VM did not start | The VM exited during boot, its agent did not answer, or its network relay failed. | Try again. Close other virtual machine programs. If it repeats, report it with the logs. | P1 | 16 | `sandboxBootFailed`, `display:chat/SandboxNotice.tsx#boot-failure`, `cli:run#sandbox-reason`, `vm:Boot#vm-exited` |
| Sandbox | `sandbox-folder-access` | The sandbox cannot open a folder | On Windows, giving the sandbox access to a folder outside your user folder needs administrator rights. | Accept the administrator prompt, or move the project into your user folder. | P2 | 6 | `helper:terminals/sandbox.rs::default_grant`, `container:grant-no-admin-read-marker`, `container:needs-admin-marker`, `container:list-no-cap` |
| Sandbox | `git-turned-off` | Draggy's git is turned off for this project | A sandbox command created or changed a git repository, the repository cannot be shared read-only, or the marker file cannot be read. | Look at the repository Draggy names. Remove it, or the marker file, to turn git back on. | P2 | 13 | `sandboxGitOffUnreadable`, `sandbox-git-off:unreadable`, `display:chat/SandboxNotice.tsx#git-off-error`, `cli:run#git-off-notice` |
| Files | `file-unreadable` | This file cannot be read | The format is not supported (for example HEIC, or an unknown type) or the file is damaged. | Convert it to a common format such as PNG, JPEG, PDF or DOCX, then attach it again. | P1 | 27 | `canvasCouldNotOpen`, `previewUnavailable`, `unreadableImage`, `imageUnavailable` |
| Files | `file-too-large` | The file is too large | The file is over a limit: an attachment, a pasted video over 200 MB, or a video over 4 GB or 4 hours. | Attach videos with Add files, or send a shorter or smaller file. | P2 | 8 | `fileTooLarge`, `videoTooLargeToPaste`, `attachment-reason:fileTooLarge`, `video-reason:fileTooLarge` |
| Files | `pdf-unreadable` | This PDF has no readable text | The PDF is password protected, or it is a scan made of images. | Remove the password, or run text recognition on the scan first. | P2 | 6 | `ipc:read-document`, `OfficeError::PdfPassword`, `OfficeError::PdfOpen`, `OfficeError::PdfNoText` |
| Files | `video-failed` | Draggy could not read this video | Video support is missing ffmpeg, ffmpeg failed or timed out, or the file has no video stream. | Convert the video to MP4. If ffmpeg is missing, reinstall Draggy. | P2 | 29 | `videoIndexFailed`, `ffmpegMissing`, `video-reason:ffmpegMissing`, `display:chat/VideoAttachment.tsx#index-error` |
| Voice | `microphone-blocked` | Draggy cannot use the microphone | The operating system blocks microphone access, or no microphone is connected. | Allow the microphone for Draggy in the system privacy settings, then try again. | P1 | 3 | `micBlocked`, `micBlockedWindows`, `micUnavailable` |
| Voice | `speech-recognition-failed` | Speech recognition did not start | The speech detector or recognition model could not be downloaded or loaded. | Check the connection and try again. | P2 | 8 | `literal:talkModel#not-in-folder`, `literal:vad#timeout`, `literal:vadWorker#download`, `literal:speechWorker#read` |
| Voice | `voice-output-unavailable` | No voice is available | No speech voices are installed, or the natural voice does not speak this language yet. | Install a system voice for your language, or use a cloud voice. | P2 | 6 | `naturalVoiceUnavailable`, `voiceOutputUnavailable`, `literal:neuralVoice#timeout`, `literal:supertonic#download` |
| Extensions | `mcp-server-failed` | An MCP server did not start | The server's command was not found (node, npx or uvx missing), it stopped during the handshake, or the remote address did not answer. | Install the runtime the server needs, check its command and address, and read the server's own message. | P1 | 14 | `serverFailed`, `couldNotAddServer`, `display:extensions/RemoteServers.tsx#save-error`, `display:settings/McpPanel.tsx#add-error` |
| Extensions | `mcp-sign-in-failed` | Signing in to an MCP server failed | The sign-in server refused, the sign-in timed out, or the browser could not return to Draggy. | Sign in again and finish within a few minutes. Allow the browser to open the link back to Draggy. | P2 | 14 | `signInFailed`, `helper:mcp/redirect.rs::listen`, `helper:mcp/redirect.rs::callback`, `ipc:mcp:sign-in` |
| Automation | `hook-failed` | A hook failed or was skipped | A hook's command failed or timed out, the project's hooks are not trusted, or an entry is invalid. | Run the hook's command by hand to see the error. Trust the project's hooks in Settings, under Hooks. | P2 | 6 | `hookFailedNotice`, `hooksSkipped`, `hooksUntrustedNotice`, `hooksChanged` |
| Automation | `routine-failed` | A routine did not finish | A step failed, or needed an approval nobody could give. | Open the run to see the step. Use Accept edits mode for routines. | P2 | 1 | `routineRunFailed` |
| Automation | `telegram-pairing-failed` | Telegram pairing failed | Telegram is off, the chat is not paired, or too many wrong codes locked pairing. | Turn Telegram on, wait for the lock to end, then pair again. | P2 | 7 | `telegramLocked`, `ipc:telegram:pair-start`, `ipc:telegram:send`, `ipc:telegram:send+telegram:set-enabled+telegram:` |
| Workspace | `terminal-unavailable` | The terminal is not available | The shell Draggy starts is not installed, or the terminal could not be created. | Install the shell, or pick another in Settings. | P2 | 6 | `terminalUnavailable`, `terminalFailed`, `helper:terminals/pty.rs::new_id`, `ipc:commands:run` |
| Workspace | `git-command-failed` | Git could not do this | Git is missing, the folder is not a repository, git's own command failed, or the repository's configuration could run programs. | Read git's message. Install git if it is missing. | P2 | 13 | `gitSwitchFailed`, `checksError`, `literal:useProjectChecks#read`, `display:diff/DiffPane.tsx#git-error` |
| Workspace | `rewind-failed` | The rewind could not finish | Files changed outside the chat, or could not be checked or restored. | Check the files Draggy names and restore them by hand if needed. | P2 | 5 | `rewindFailed`, `rewindCheckFailed`, `rewindMovedAway`, `rewind-kind:apply` |
| Workspace | `library-indexing-failed` | The library could not be indexed | The embedding model is missing or failed, or the folder is gone. | Download the embedding model in Settings, then index again. | P2 | 10 | `embedModelFailed`, `indexingFailed`, `display:settings/LibraryPanel.tsx#error`, `ipc:library:search` |
| Workspace | `api-server-refused` | Draggy's local API refused a request | For programs that call Draggy's API: wrong key, a call from a web page or another computer, an unknown model, or Draggy is busy. | Check the key and the model name, call 127.0.0.1, and retry later when busy. | P2 | 19 | `literal:api#no-model`, `literal:api#cancelled`, `api:403#web-page`, `api:403#not-loopback` |


**If 79 is too many:** the seven sandbox entries can become three (cannot run here, not set up, did not start), the four file entries two (cannot read, too large), and the three voice entries one. That gives 33 new entries. The cost is that each merged entry carries several fixes and the reader has to find theirs.

### Messages that map to an existing entry but do not link to it (a')

| Existing slug | Messages | Example keys |
|---|---|---|
| `account-runtime-unavailable` | 20 | `helper:ipc/providers/account.rs::install`, `helper:ipc/providers/account.rs::new`, `helper:ipc/providers/account.rs::list_models`, `helper:ipc/providers/account/session.rs::refu`, `helper:ipc/providers/account/codex.rs::models` |
| `provider-unknown-error` | 17 | `ipc:providers:models`, `ipc:providers:models+providers:test`, `tts:speak#failed`, `tts:speak#http-{status}`, `cli:model#http-status` |
| `engine-would-not-start` | 9 | `boot-key:missingGgufEngine`, `ipc:gguf:start`, `colibri:install#no-checksum`, `colibri:install#checksum`, `colibri:install#url-refused` |
| `provider-unreachable` | 5 | `errorKindNetwork`, `turn-error-kind:network`, `turn-classify:network`, `cli:model#unreachable`, `cli:model#broke-mid-answer` |
| `image-not-supported` | 4 | `visionUnsupported`, `videoNoVisionNote`, `imageReferenceDropped`, `attachment-reason:visionUnsupported` |
| `context-too-long` | 4 | `errorKindContext`, `turn-error-kind:context`, `turn-classify:context`, `literal:agentLoop#ran-out` |
| `account-signed-out` | 4 | `helper:ipc/providers/account.rs::sign_in`, `helper:ipc/providers/account.rs::open_sign_in`, `ipc:providers:account-submit-code`, `sign-in:refused-or-login` |
| `engine-unreachable` | 3 | `errorKindEngine`, `turn-error-kind:engine`, `turn-classify:engine` |
| `out-of-memory` | 3 | `errorKindMemory`, `turn-error-kind:memory`, `turn-classify:memory` |
| `provider-rate-limited` | 3 | `errorKindRateLimit`, `turn-error-kind:rate-limit`, `turn-classify:rate-limit` |
| `port-in-use` | 2 | `display:settings/ApiServerField.tsx#status-er`, `ipc:api-server:configure` |
| `provider-invalid-key` | 1 | `cli:model#invalid-key` |

### Shown, but proposed as "no entry" (b-x)

| Reason | Messages | Areas | Example keys |
|---|---|---|---|
| input check or stop notice that names its own fix, for the person who typed it | 134 | app, cli, engine, shell | `importNoteInvalid`, `importReasonBadName`, `importReasonCopy`, `importReasonGone`, `compactLimitInvalid` |
| status label next to an item; the cause, if any, is shown in the item | 25 | app | `stepFailed`, `rewindBlocked`, `rewindChangedOutside`, `modelUnavailable`, `backgroundTaskFailed` |
| notice that already says what happened and what to do; no failure to fix | 17 | app | `rewindBlockedWarning`, `rewindOverwriteWarning`, `mcpUnavailable`, `routineModeNote`, `telegramUnavailable` |
| internal guard; reaching it is a bug, the generic entry covers it | 16 | shell | `helper:key_file.rs::read_or_create_secre`, `helper:chat_gateway.rs::restrict_csp`, `helper:storage/checkpoints.rs::action_of`, `ipc:(shared)#storage`, `helper:ipc/staging.rs::stage` |
| prices keep the last good list and say so; nothing to fix | 14 | app, shell | `priceUpdateFailed`, `display:settings/PricesGroup.tsx#price-e`, `ipc:pricing:configure+pricing:refresh`, `ipc:(shared)#pricing` |
| classification step, the message is listed under its key | 1 | app | `turn-classify:budget` |

If Lucki wants these covered too, the umbrella entries would be: "A step failed" (status labels), "Draggy refused this input" (input checks), "The CLI refused its arguments" (exit code 2), "The editor sent a request Draggy cannot take" (ACP), "The local API refused the request body" (HTTP 400), "Prices could not be updated". The CLI exit codes belong on the CLI docs page as a table, not on the error page.

## Model only (c)

| Area | Messages | Example keys |
|---|---|---|
| App renderer | 30 | `browserActionFailed`, `createFileFailed`, `toolCallFailed`, `endedFailed`, `endedFailedCode` |
| App shell (Tauri) | 56 | `helper:terminals/vm.rs::install`, `ipc:(shared)#prepare`, `helper:terminals/vm.rs::run`, `helper:terminals/tasks.rs (task exit err`, `helper:terminals/tasks.rs::start` |
| Core libraries | 15 | `TransportError::NoAnswer`, `TransportError::Server`, `TransportError::Json`, `tool:return-path`, `tool:files` |
| CLI, API, ACP | 21 | `print:GitOff#norepo`, `tool:dispatch#no-tool`, `tool:read_file#too-big`, `tool:read_file#not-text`, `tool:read_file#io` |
| Engines, models, images | 1 | `code:E_CANCELLED` |
| Sandbox, launcher, installer | 47 | `vm:SandboxError::Cwd`, `vm:SandboxError::Agent`, `vm:Agent#connection-refused`, `vm:Agent#relay-before-ready`, `vm:Agent#relay-unknown-frame` |

These are tool results: the model reads them and usually tries something else. The user sees them only folded inside a tool card. They need no entry. The registry records each source once as "model only" so the test does not ask for one.

## Internal or never shown (d)

| Reason | Messages | Example keys |
|---|---|---|
| should not happen; the generic entry covers it if it does | 125 | `errorTitle`, `errorFallback`, `literal:llama#desktop-only`, `literal:cloudVoice#desktop-only`, `literal:imageJob#no-engine`, `display:ErrorBoundary.tsx#error-message` |
| log only, never shown | 65 | `cdp:bad-protocol-reply`, `startup:git-state`, `splash:updater-unavailable`, `splash:launch-check-failed`, `splash:launch-check-timed-out`, `splash:launch-download-failed` |
| no caller in the app shows it | 22 | `ipc:hooks:run+shell:open`, `ipc:tier:catalog+tier:report`, `ipc:tier:report`, `ipc:shell:open`, `ipc:telegram:ask-approval`, `ipc:import:apply` |
| no caller in the app shows it, or it is never raised | 21 | `helper:chat_gateway.rs::refuse`, `kind:account-access-denied`, `ipc:chat-gateway#unauthorized`, `ipc:chat-gateway#too-large`, `ipc:chat-gateway#unreachable`, `code:usb-drive` |

"Should not happen" rows are invariants (a bad IPC argument, a window calling a channel it may not, a missing internal file, a malformed internal answer). If one ever shows, the umbrella entry `unexpected-error` covers it: copy the details and report it. An entry per invariant would teach nothing.

## Proposal: how an error links to its entry

Today two tables carry slugs (`BY_KIND` and `IMAGE_ERRORS` in `engineErrors.ts`), and the docs test greps that file for `slug: "..."`. I propose one registry that every surface reads.

**One file:** `shared/errors/registry.json`, read by vitest by path and by cargo through `draggy-testkit::load`, the way the other shared fixtures are pinned.

```json
{
  "entries": ["engine-unreachable", "disk-full", "..."],
  "errors": {
    "t:downloadErrorDiskFull":          "disk-full",
    "kind:load-timeout":                "load-timeout",
    "code:E_VRAM":                      "image-out-of-memory",
    "rs:models::DownloadError::Stalled": "download-failed",
    "rs:tools::vm::Unavailable::NoKvm": "sandbox-virtualization-off",
    "show:settings/McpPanel.tsx#add":   "mcp-server-failed",
    "show:chat/AssistantTurn.tsx#raw":  "unexpected-error",
    "t:stepFailed":                     { "none": "status label; the cause is shown in the step" },
    "rs:tools::shell::ShellError::Timeout": { "none": "model only" }
  }
}
```

Five key kinds, each one the code already has: `t:` translation key, `kind:` and `code:` strings sent over IPC, `rs:` crate path plus enum variant, `show:` a place that renders text it did not write. A value is a slug, or `{ "none": "<reason>" }`.

**At runtime:**

- TypeScript: `engineErrors.ts` drops the slug fields from BY_KIND and IMAGE_ERRORS and asks the registry (`slugFor("kind:" + kind)`). `withArticle` stays. A small `failureText(site, raw)` used by the roughly 30 `show:` sites returns the raw text plus the link for `show:<site>`. That is where most of the shell's 356 messages get their link, without touching each Rust string.
- Rust: no runtime change for the app; its text reaches the renderer and the `show:` site adds the link. The CLI prints one line, `More: https://docs.draggy.org/error#<slug>`, after errors it prints from a known enum (sandbox `Unavailable`, `ProviderError` kinds, `DownloadError`), using a `fn slug(&self) -> &'static str` match next to each enum. The cargo test checks those matches against the registry.

## Proposal: the test

Three checks, each in the runner that can see the source.

1. **vitest, `app/src/__tests__/errorReference.test.ts`.**
   - Every translation key whose English text reads as a failure must be in the registry. "Reads as a failure" is a pattern over key and text (`Error|Failed|Unavailable|Blocked|Missing|Denied|Invalid|TooLarge|could not|cannot|can't|failed|not found|timed out|is missing|refused|...`, the same one used for this inventory, about 160 keys today). A false positive costs one `"none"` line. A key with an unusual name and text is missed, which is the honest limit of a naming rule.
   - Every key of BY_KIND, BY_TEXT, IMAGE_ERRORS, `ERROR_KIND_KEYS`, the sandbox reason map and `downloadErrorText` must be in the registry. These are typed tables, so they are exact.
   - Every `show:` site: the test greps `app/src` for renders of foreign text (`err.message`, `String(error)`, `.error}` inside JSX) and fails when one is not wrapped in `failureText`. This is the weakest check; a lint rule would be stronger but is a bigger change.
2. **cargo, `core/crates/testkit/tests/error_registry.rs`.** Scans `core/crates`, `app/src-tauri/src` and `app/sandbox/src` for `#[error("...")]` variants (a 20-line line scanner, no new dependency; the one used here found 155) and for `"kind": "..."` and `code: "..."` literals sent to the renderer. Each must be in the registry. Hand-written `Display` impls (ProviderError, ListError, RpcError, RuntimeUnavailable, KeystoreError, KeyError, CdpError, IpcError) are listed in the test by name, since a scanner cannot see their variants.
3. **docs, `websites/docs/tools/docs.test.mjs`.** Replaces today's grep of `engineErrors.ts`: every slug in the registry has an entry on all four pages, every entry has at least one registry key pointing at it or is in `error-ids.json` (kept for released apps), and every registry key still exists in the source (no stale keys).

**What the test cannot catch:**

- Free-form `format!` and `String` errors in the shell (most of its 356 rows) have no stable key. They are covered by the `show:` site that renders them, so each gets the site's entry, which may be the umbrella. A new `Err(format!(...))` in an existing handler needs nothing new.
- Text passed through from the operating system, a provider, llama.cpp, git or ffmpeg cannot be listed. BY_TEXT matches the known llama.cpp phrases; the rest lands on the site's entry.
- A message that is not caught by the naming pattern, a new display site that renders foreign text in an unusual way, or a new `Display` impl without `thiserror`.
- Whether an entry's text is right for the error. The test checks that a link exists, not that it helps.

## Cost and PR split

- 42 entries × 4 languages = 168 entry texts. The 37 existing entries run about 14 lines each, so roughly 600 new lines per language, 2,400 in all, plus about 700 registry lines.
- The registry, the three tests and the link changes are about 300 lines of code.

One unit per PR, each green on its own:

1. **Registry and tests.** The registry with every key found here, mapped to the 37 existing slugs, to `"none"`, or to `"todo:<proposed-slug>"`. The tests treat `todo:` as allowed but the list may only shrink, so a new error without an entry fails from day one. BY_KIND and IMAGE_ERRORS read slugs from the registry. The 75 (a') messages get their links. No new docs text.
2. **App and files:** `unexpected-error`, `startup-failed`, `update-failed`, `save-failed`, `folder-not-writable`, `file-unreadable`, `file-too-large`, `pdf-unreadable`, `video-failed` (9), plus `failureText` on the `show:` sites.
3. **Downloads, engines and providers:** `disk-full`, `offline`, `download-failed`, `download-damaged`, `address-blocked`, `model-not-found`, `engine-install-failed`, `image-setup-missing`, `provider-no-key`, `keystore-unavailable`, `spending-limit-reached` (11).
4. **Sandbox:** the nine sandbox and git entries, the CLI `More:` line, and translation keys for the Windows reasons.
5. **Voice, extensions, automation, workspace:** the remaining 13.

## What I am unsure about

- **Who sees what** is traced one hop. For the shell's IPC errors I joined each channel to its renderer callers and looked for a display pattern in the caller's file; that is a heuristic. About 280 shell rows rest on it.
- **Frequency** is a guess from the code. "internal" decides group (d), so some rows there may be wrong in either direction.
- **The (b-x) split** is my call. Lucki asked for every error; he may want the umbrella entries instead.
- **Windows launcher messages** (`app/sandbox/src/container.rs`, exit codes 64 to 74): where the app shows them is not traced; I put them under `sandbox-folder-access` and `sandbox-did-not-start`.
- **ACP** errors are shown by the editor, not by Draggy; I treated them as protocol errors with no entry.
- **Model-not-found**: whether Draggy can download gated Hugging Face models with a token was not checked; the proposed fix assumes it cannot.

## Full table

One row per message. Group as above. Entry: the existing or proposed slug, or the reason for no entry. Audience and frequency come from the extraction pass. Raised and shown are paths from the repository root.


### App renderer

| Key | English text or pattern | Raised at | Shown at | Sees it | Freq | Group | Entry |
|---|---|---|---|---|---|---|---|
| `accountLimitReached` | {provider} has used up the plan's allowance for now. Wait for it to reset, or pick another model. | app/src/ai/engineErrors.ts:44 | app/src/providers/ProviderRows.tsx:222 | app | occasional | a | account-limit-reached |
| `accountLimitReachedUntil` | {provider} has used up the plan's allowance until {time}. Wait for it to reset, or pick another model. | app/src/ai/engineErrors.ts:114 | app/src/providers/ProviderRows.tsx:222 | app | occasional | a | account-limit-reached |
| `engine-kind:account-limit-reached` | {provider} has used up the plan's allowance for now. Wait for it to reset, or pick another model. | app/src/ai/engineErrors.ts:44 | app/src/providers/ProviderRows.tsx:222 | app | occasional | a | account-limit-reached |
| `engine-kind:account-limit-reached+resetsAt` | {provider} has used up the plan's allowance until {time}. Wait for it to reset, or pick another model. | app/src/ai/engineErrors.ts:113 | app/src/providers/ProviderRows.tsx:222 | app | occasional | a | account-limit-reached |
| `accountRuntimeUnavailable` | {provider} could not be started on this computer. Try again in a moment. | app/src/ai/engineErrors.ts:45 | app/src/providers/ProviderRows.tsx:222 | app | occasional | a | account-runtime-unavailable |
| `engine-kind:account-runtime-unavailable` | {provider} could not be started on this computer. Try again in a moment. | app/src/ai/engineErrors.ts:45 | app/src/providers/ProviderRows.tsx:222 | app | occasional | a | account-runtime-unavailable |
| `accountSignedOut` | {provider} is signed out. Sign in again in Settings, under Providers. | app/src/ai/engineErrors.ts:43 | app/src/providers/ProviderRows.tsx:222 | app | occasional | a | account-signed-out |
| `engine-kind:account-signed-out` | {provider} is signed out. Sign in again in Settings, under Providers. | app/src/ai/engineErrors.ts:43 | app/src/providers/ProviderRows.tsx:222 | app | occasional | a | account-signed-out |
| `engine-kind:another-model` | Another model was started before this one finished loading. | app/src/ai/engineErrors.ts:26 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | another-model-started |
| `engineAnotherModelStarted` | Another model was started before this one finished loading. | app/src/ai/engineErrors.ts:26 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | another-model-started |
| `engine-kind:colibri-blocked` | Windows blocked the colibri engine from starting. Smart App Control may be on. Draggy does not change that setting. | app/src/ai/engineErrors.ts:33 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | colibri-blocked-by-windows |
| `engineColibriBlocked` | Windows blocked the colibri engine from starting. Smart App Control may be on. Draggy does not change that setting. | app/src/ai/engineErrors.ts:33 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | colibri-blocked-by-windows |
| `engine-kind:colibri-io` | colibri could not read {model} from the drive. Check that the drive is connected, then try again. | app/src/ai/engineErrors.ts:30 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | colibri-disk-read |
| `engineColibriDiskRead` | colibri could not read {model} from the drive. Check that the drive is connected, then try again. | app/src/ai/engineErrors.ts:30 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | colibri-disk-read |
| `engine-kind:colibri-format` | The files of {model} are not in a format colibri can read. Download the model again. | app/src/ai/engineErrors.ts:31 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | colibri-model-format |
| `engineColibriFormat` | The files of {model} are not in a format colibri can read. Download the model again. | app/src/ai/engineErrors.ts:31 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | colibri-model-format |
| `engine-kind:colibri-nomem` | {model} needs more memory than this computer has free. Close other programs, lower the context size, or choose a smaller model. | app/src/ai/engineErrors.ts:29 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | colibri-out-of-memory |
| `engineColibriNoMemory` | {model} needs more memory than this computer has free. Close other programs, lower the context size, or choose a smaller model. | app/src/ai/engineErrors.ts:29 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | colibri-out-of-memory |
| `engine-kind:colibri-unsupported` | This version of colibri cannot run {model}. Update the engine or choose another model. | app/src/ai/engineErrors.ts:32 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | colibri-unsupported-model |
| `engineColibriUnsupported` | This version of colibri cannot run {model}. Update the engine or choose another model. | app/src/ai/engineErrors.ts:32 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | colibri-unsupported-model |
| `engine-text:exceeds? the available context size \| context s` | This conversation is longer than the model can hold at once. Start a new chat, or choose a larger context size for this model. | app/src/ai/engineErrors.ts:9 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | context-too-long |
| `engineContextTooLong` | This conversation is longer than the model can hold at once. Start a new chat, or choose a larger context size for this model. | app/src/ai/engineErrors.ts:9 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | context-too-long |
| `engine-text:invalid magic characters\|not within the file bo` | The model file looks damaged or incomplete. Remove it and download it again. | app/src/ai/engineErrors.ts:15 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | damaged-model-file |
| `engineDamagedModelFile` | The model file looks damaged or incomplete. Remove it and download it again. | app/src/ai/engineErrors.ts:15 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | damaged-model-file |
| `engine-kind:stopped-loading` | The model engine stopped while loading {model} (exit code {code}){detail} | app/src/ai/engineErrors.ts:24 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | engine-stopped-loading |
| `engine-kind:stopped-loading+text` | The model engine stopped while loading {model} (exit code {code}){detail} | app/src/ai/engineErrors.ts:105 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | engine-stopped-loading |
| `engineStoppedLoading` | The model engine stopped while loading {model} (exit code {code}){detail} | app/src/ai/engineErrors.ts:24 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | engine-stopped-loading |
| `engine-unreachable` | Draggy could not reach its model engine. It may have stopped, so send the message again to start it. | app/src/ai/engineErrors.ts:164 | app/src/voice/reply.ts:147 | app | occasional | a | engine-unreachable |
| `engineUnreachable` | Draggy could not reach its model engine. It may have stopped, so send the message again to start it. | app/src/ai/engineErrors.ts:164 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | engine-unreachable |
| `engine-empty-text` | The model engine could not be started. | app/src/ai/engineErrors.ts:118 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | engine-would-not-start |
| `engine-kind:engine-missing` | The local GGUF engine is missing from this install. Please reinstall Draggy. | app/src/ai/engineErrors.ts:27 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | engine-would-not-start |
| `engineWouldNotStart` | The model engine could not be started. | app/src/ai/engineErrors.ts:118 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | engine-would-not-start |
| `missingGgufEngine` | The local GGUF engine is missing from this install. Please reinstall Draggy. | app/src/boot/bootSequence.ts:211 | app/src/onboarding/DownloadBar.tsx:37 | app | occasional | a | engine-would-not-start |
| `image-code:unsupported-cpu` | This processor lacks an instruction the image engine needs, so it cannot run here. | app/src/ai/engineErrors.ts:135 | app/src/chat/ImageCard.tsx:137 | app | occasional | a | image-engine-unsupported-cpu |
| `imageErrorUnsupportedCpu` | This processor lacks an instruction the image engine needs, so it cannot run here. | app/src/ai/engineErrors.ts:135 | app/src/chat/ImageCard.tsx:137 | app | occasional | a | image-engine-unsupported-cpu |
| `image-code:E_CRASH` | The image engine stopped while drawing, twice in a row, so Draggy gave up rather than keep restarting it. | app/src/ai/engineErrors.ts:133 | app/src/chat/ImageCard.tsx:137 | app | occasional | a | image-engine-would-not-start |
| `image-code:E_ENGINE_START` | The image engine did not start: {reason} | app/src/ai/engineErrors.ts:131 | app/src/chat/ImageCard.tsx:137 | app | occasional | a | image-engine-would-not-start |
| `image-code:E_LOAD_TIMEOUT` | The image model took too long to load. Try again, or choose a smaller image model. | app/src/ai/engineErrors.ts:132 | app/src/chat/ImageCard.tsx:137 | app | occasional | a | image-engine-would-not-start |
| `image-code:missing-library` | The image engine is missing a library it needs. Reinstall it in Settings, under Models. | app/src/ai/engineErrors.ts:134 | app/src/chat/ImageCard.tsx:137 | app | occasional | a | image-engine-would-not-start |
| `imageErrorCrash` | The image engine stopped while drawing, twice in a row, so Draggy gave up rather than keep restarting it. | app/src/ai/engineErrors.ts:133 | app/src/chat/ImageCard.tsx:137 | app | occasional | a | image-engine-would-not-start |
| `imageErrorEngineStart` | The image engine did not start: {reason} | app/src/ai/engineErrors.ts:131 | app/src/chat/ImageCard.tsx:137 | app | occasional | a | image-engine-would-not-start |
| `imageErrorLoadTimeout` | The image model took too long to load. Try again, or choose a smaller image model. | app/src/ai/engineErrors.ts:132 | app/src/chat/ImageCard.tsx:137 | app | occasional | a | image-engine-would-not-start |
| `imageErrorMissingLibrary` | The image engine is missing a library it needs. Reinstall it in Settings, under Models. | app/src/ai/engineErrors.ts:134 | app/src/chat/ImageCard.tsx:137 | app | occasional | a | image-engine-would-not-start |
| `image-code:E_MODEL_HASH` | The downloaded image model did not match its checksum, so it was removed. Download it again. | app/src/ai/engineErrors.ts:139 | app/src/chat/ImageCard.tsx:137 | app | occasional | a | image-model-damaged |
| `imageErrorModelDamaged` | The downloaded image model did not match its checksum, so it was removed. Download it again. | app/src/ai/engineErrors.ts:139 | app/src/chat/ImageCard.tsx:137 | app | occasional | a | image-model-damaged |
| `engine-text:image input is not supported` | This model cannot read images: the engine could not load its image projector. Send the message without the image, or choose another model. | app/src/ai/engineErrors.ts:8 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | image-not-supported |
| `engineImageNotSupported` | This model cannot read images: the engine could not load its image projector. Send the message without the image, or choose another model. | app/src/ai/engineErrors.ts:8 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | image-not-supported |
| `image-code:E_VRAM` | There is not enough memory for this image model: it needs about {needGB} GB. Unload the chat model or pick a smaller image model. | app/src/ai/engineErrors.ts:129 | app/src/chat/ImageCard.tsx:137 | app | occasional | a | image-out-of-memory |
| `imageErrorMemory` | There is not enough memory for this image model: it needs about {needGB} GB. Unload the chat model or pick a smaller image model. | app/src/ai/engineErrors.ts:129 | app/src/chat/ImageCard.tsx:137 | app | occasional | a | image-out-of-memory |
| `engine-kind:load-timeout` | {model} took too long to load. Try again, or choose a smaller model. | app/src/ai/engineErrors.ts:23 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | load-timeout |
| `engineLoadTimeout` | {model} took too long to load. Try again, or choose a smaller model. | app/src/ai/engineErrors.ts:23 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | load-timeout |
| `engine-text:failed to load GGUF split\|failed to open GGUF f` | A file this model needs could not be opened. Remove the model and download it again so every part is there. | app/src/ai/engineErrors.ts:16 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | missing-model-file |
| `engineMissingModelFile` | A file this model needs could not be opened. Remove the model and download it again so every part is there. | app/src/ai/engineErrors.ts:16 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | missing-model-file |
| `engine-kind:parts-missing` | {model} is stored in several files and some are missing ({parts}). Remove it and download it again to get every part. | app/src/ai/engineErrors.ts:25 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | model-parts-missing |
| `engineModelPartsMissing` | {model} is stored in several files and some are missing ({parts}). Remove it and download it again to get every part. | app/src/ai/engineErrors.ts:25 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | model-parts-missing |
| `engine-text:^ loading model.? $ (whole message)` | The model is still loading. Wait a moment, then send the message again. | app/src/ai/engineErrors.ts:12 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | model-still-loading |
| `engineModelStillLoading` | The model is still loading. Wait a moment, then send the message again. | app/src/ai/engineErrors.ts:12 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | model-still-loading |
| `engine-text:out of memory\|failed to allocate\|cudaMalloc\|O` | There is not enough memory to run this model at this size. Choose a smaller model or a smaller context, or close other programs that use ... | app/src/ai/engineErrors.ts:13 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | out-of-memory |
| `engineOutOfMemory` | There is not enough memory to run this model at this size. Choose a smaller model or a smaller context, or close other programs that use ... | app/src/ai/engineErrors.ts:13 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | out-of-memory |
| `engine-kind:port-in-use` | Another program is using the port the engine needs. Close it and try again. | app/src/ai/engineErrors.ts:28 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | port-in-use |
| `engine-text:couldn't bind HTTP server socket\|address alread` | Another program is using the port the engine needs. Close it and try again. | app/src/ai/engineErrors.ts:17 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | port-in-use |
| `enginePortInUse` | Another program is using the port the engine needs. Close it and try again. | app/src/ai/engineErrors.ts:17 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | port-in-use |
| `engine-kind:provider-context-too-long` | {provider} cannot take a conversation this long for this model. Start a new chat. | app/src/ai/engineErrors.ts:39 | app/src/providers/ProviderRows.tsx:222 | app | occasional | a | provider-context-too-long |
| `providerContextTooLong` | {provider} cannot take a conversation this long for this model. Start a new chat. | app/src/ai/engineErrors.ts:39 | app/src/providers/ProviderRows.tsx:222 | app | occasional | a | provider-context-too-long |
| `engine-kind:provider-invalid-key` | {provider} did not accept the API key. Check it in Settings, under Providers. | app/src/ai/engineErrors.ts:35 | app/src/providers/ProviderRows.tsx:222 | app | occasional | a | provider-invalid-key |
| `providerInvalidKey` | {provider} did not accept the API key. Check it in Settings, under Providers. | app/src/ai/engineErrors.ts:35 | app/src/providers/ProviderRows.tsx:222 | app | occasional | a | provider-invalid-key |
| `engine-kind:provider-model-not-found` | {provider} does not offer this model. Choose another one in the model menu. | app/src/ai/engineErrors.ts:38 | app/src/providers/ProviderRows.tsx:222 | app | occasional | a | provider-model-not-found |
| `providerModelNotFound` | {provider} does not offer this model. Choose another one in the model menu. | app/src/ai/engineErrors.ts:38 | app/src/providers/ProviderRows.tsx:222 | app | occasional | a | provider-model-not-found |
| `engine-kind:provider-no-credit` | {provider} says the account has no credit or quota left. | app/src/ai/engineErrors.ts:36 | app/src/providers/ProviderRows.tsx:222 | app | occasional | a | provider-no-credit |
| `providerNoCredit` | {provider} says the account has no credit or quota left. | app/src/ai/engineErrors.ts:36 | app/src/providers/ProviderRows.tsx:222 | app | occasional | a | provider-no-credit |
| `engine-kind:provider-rate-limited` | {provider} is limiting requests right now. Wait a moment, then send the message again. | app/src/ai/engineErrors.ts:37 | app/src/providers/ProviderRows.tsx:222 | app | occasional | a | provider-rate-limited |
| `providerRateLimited` | {provider} is limiting requests right now. Wait a moment, then send the message again. | app/src/ai/engineErrors.ts:37 | app/src/providers/ProviderRows.tsx:222 | app | occasional | a | provider-rate-limited |
| `engine-kind:provider-refused` | {provider} declined to answer this request. | app/src/ai/engineErrors.ts:40 | app/src/providers/ProviderRows.tsx:222 | app | occasional | a | provider-refused |
| `providerRefused` | {provider} declined to answer this request. | app/src/ai/engineErrors.ts:40 | app/src/providers/ProviderRows.tsx:222 | app | occasional | a | provider-refused |
| `engine-kind:provider-region-unavailable` | {provider} is not available in your country or region. | app/src/ai/engineErrors.ts:41 | app/src/providers/ProviderRows.tsx:222 | app | occasional | a | provider-region-unavailable |
| `providerRegionUnavailable` | {provider} is not available in your country or region. | app/src/ai/engineErrors.ts:41 | app/src/providers/ProviderRows.tsx:222 | app | occasional | a | provider-region-unavailable |
| `engine-kind:provider-unknown-error` | {provider} reported a problem: {text} | app/src/ai/engineErrors.ts:42 | app/src/providers/ProviderRows.tsx:222 | app | occasional | a | provider-unknown-error |
| `providerUnknownError` | {provider} reported a problem: {text} | app/src/ai/engineErrors.ts:42 | app/src/providers/ProviderRows.tsx:222 | app | occasional | a | provider-unknown-error |
| `engine-kind:provider-unreachable` | {provider} could not be reached. Check the connection, or that the server is running. | app/src/ai/engineErrors.ts:34 | app/src/providers/ProviderRows.tsx:222 | app | occasional | a | provider-unreachable |
| `providerUnreachable` | {provider} could not be reached. Check the connection, or that the server is running. | app/src/ai/engineErrors.ts:34 | app/src/providers/ProviderRows.tsx:222 | app | occasional | a | provider-unreachable |
| `engine-text:failed to parse (messages\|tool call)` | The engine could not read a tool call in this conversation. Send the message again, and if it keeps failing, try another model. | app/src/ai/engineErrors.ts:10 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | tool-call-unreadable |
| `engineToolCallUnreadable` | The engine could not read a tool call in this conversation. Send the message again, and if it keeps failing, try another model. | app/src/ai/engineErrors.ts:10 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | tool-call-unreadable |
| `engine-unrecognised-text` | The model engine reported a problem: {text} | app/src/ai/engineErrors.ts:124 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | unknown-engine-error |
| `engineUnknownProblem` | The model engine reported a problem: {text} | app/src/ai/engineErrors.ts:124 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | unknown-engine-error |
| `engine-text:unknown model architecture` | This version of the engine does not support this model yet. Update Draggy to get a newer engine, or choose another model. | app/src/ai/engineErrors.ts:14 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | unsupported-architecture |
| `engineUnsupportedArchitecture` | This version of the engine does not support this model yet. Update Draggy to get a newer engine, or choose another model. | app/src/ai/engineErrors.ts:14 | app/src/agent/agentLoop.ts:1810 | app | occasional | a | unsupported-architecture |
| `errorKindContext` | The conversation no longer fits in the model's context. | app/src/chat/AssistantTurn.tsx:44 | app/src/chat/AssistantTurn.tsx:139 | app | occasional | a' | context-too-long |
| `literal:agentLoop#ran-out` | The reply ran out of context. | app/src/agent/agentLoop.ts:2145 | app/src/chat/AssistantTurn.tsx:466 | app | occasional | a' | context-too-long |
| `turn-classify:context` | (classification only; shown via turn-error-kind:context) | app/src/agent/turnHistory.ts:191 | app/src/chat/AssistantTurn.tsx:139 | app | occasional | a' | context-too-long |
| `turn-error-kind:context` | The conversation no longer fits in the model's context. | app/src/chat/AssistantTurn.tsx:44 | app/src/chat/AssistantTurn.tsx:139 | app | occasional | a' | context-too-long |
| `errorKindEngine` | The model engine stopped. | app/src/chat/AssistantTurn.tsx:44 | app/src/chat/AssistantTurn.tsx:139 | app | occasional | a' | engine-unreachable |
| `turn-classify:engine` | (classification only; shown via turn-error-kind:engine) | app/src/agent/turnHistory.ts:194 | app/src/chat/AssistantTurn.tsx:139 | app | occasional | a' | engine-unreachable |
| `turn-error-kind:engine` | The model engine stopped. | app/src/chat/AssistantTurn.tsx:44 | app/src/chat/AssistantTurn.tsx:139 | app | occasional | a' | engine-unreachable |
| `boot-key:missingGgufEngine` | The local GGUF engine is missing from this install. Please reinstall Draggy. | app/src/boot/bootSequence.ts:211 | app/src/StartupScreen.tsx:88 | app | occasional | a' | engine-would-not-start |
| `attachment-reason:visionUnsupported` | this model cannot read images | app/src/chat/attachments.ts:85 | app/src/chat/useChatSession.ts:409 | app | occasional | a' | image-not-supported |
| `imageReferenceDropped` | This model could not use the reference picture, so it drew from the text alone. | app/src/chat/ImageCard.tsx:130 | app/src/chat/ImageCard.tsx:130 | app | occasional | a' | image-not-supported |
| `videoNoVisionNote` | This model cannot see video frames | app/src/chat/useChatSession.ts:398 | app/src/chat/useChatSession.ts:398 | app | occasional | a' | image-not-supported |
| `visionUnsupported` | this model cannot read images | app/src/chat/attachments.ts:85 | app/src/chat/useChatSession.ts:409 | app | occasional | a' | image-not-supported |
| `errorKindMemory` | There is not enough memory for this model. | app/src/chat/AssistantTurn.tsx:44 | app/src/chat/AssistantTurn.tsx:139 | app | occasional | a' | out-of-memory |
| `turn-classify:memory` | (classification only; shown via turn-error-kind:memory) | app/src/agent/turnHistory.ts:189 | app/src/chat/AssistantTurn.tsx:139 | app | occasional | a' | out-of-memory |
| `turn-error-kind:memory` | There is not enough memory for this model. | app/src/chat/AssistantTurn.tsx:44 | app/src/chat/AssistantTurn.tsx:139 | app | occasional | a' | out-of-memory |
| `display:settings/ApiServerField.tsx#status-error` | {passthrough: API server status.error appended after apiServerStopped} | app/src/settings/ApiServerField.tsx:298 | app/src/settings/ApiServerField.tsx:298 | app | occasional | a' | port-in-use |
| `errorKindRateLimit` | The provider is limiting requests. Wait a moment and try again. | app/src/chat/AssistantTurn.tsx:44 | app/src/chat/AssistantTurn.tsx:139 | app | occasional | a' | provider-rate-limited |
| `turn-classify:rate-limit` | (classification only; shown via turn-error-kind:rate-limit) | app/src/agent/turnHistory.ts:192 | app/src/chat/AssistantTurn.tsx:139 | app | occasional | a' | provider-rate-limited |
| `turn-error-kind:rate-limit` | The provider is limiting requests. Wait a moment and try again. | app/src/chat/AssistantTurn.tsx:44 | app/src/chat/AssistantTurn.tsx:139 | app | occasional | a' | provider-rate-limited |
| `errorKindNetwork` | The connection failed. | app/src/chat/AssistantTurn.tsx:44 | app/src/chat/AssistantTurn.tsx:139 | app | occasional | a' | provider-unreachable |
| `turn-classify:network` | (classification only; shown via turn-error-kind:network) | app/src/agent/turnHistory.ts:193 | app/src/chat/AssistantTurn.tsx:139 | app | occasional | a' | provider-unreachable |
| `turn-error-kind:network` | The connection failed. | app/src/chat/AssistantTurn.tsx:44 | app/src/chat/AssistantTurn.tsx:139 | app | occasional | a' | provider-unreachable |
| `download-text:refused by outbound security policy` | Draggy's network rules blocked this download address. | app/src/downloadErrors.ts:8 | app/src/onboarding/DownloadBar.tsx:34 | app | occasional | b | address-blocked |
| `downloadErrorRefused` | Draggy's network rules blocked this download address. | app/src/downloadErrors.ts:8 | app/src/onboarding/DownloadBar.tsx:34 | app | occasional | b | address-blocked |
| `literal:api#cancelled` | The request was cancelled. | app/src/api/answer.ts:129 | unknown | unknown | occasional | b | api-server-refused |
| `literal:api#no-model` | No model is selected in Draggy yet. | app/src/api/answer.ts:64 | unknown | unknown | occasional | b | api-server-refused |
| `boot-key:notEnoughSpace` | Not enough disk space | app/src/boot/bootSequence.ts:243 | app/src/StartupScreen.tsx:88 | app | occasional | b | disk-full |
| `download-text:os error 112\|not enough space\|no space left` | The disk is full. Free some space, then try again. | app/src/downloadErrors.ts:5 | app/src/onboarding/DownloadBar.tsx:34 | app | occasional | b | disk-full |
| `downloadErrorDiskFull` | The disk is full. Free some space, then try again. | app/src/downloadErrors.ts:5 | app/src/onboarding/DownloadBar.tsx:34 | app | occasional | b | disk-full |
| `notEnoughSpace` | Not enough disk space | app/src/boot/bootSequence.ts:243 | app/src/StartupScreen.tsx:88 | app | occasional | b | disk-full |
| `onbNoOptionFits` | There is not enough free space for any model. The smallest needs {size}. | app/src/onboarding/steps/LocalModel.tsx:137 | app/src/onboarding/steps/LocalModel.tsx:137 | app | occasional | b | disk-full |
| `onbNotEnoughDisk` | Not enough free space: needs {size} | app/src/onboarding/steps/LocalModel.tsx:128 | app/src/onboarding/steps/LocalModel.tsx:128 | app | occasional | b | disk-full |
| `download-text:checksum mismatch` | The downloaded file was damaged. Try again. | app/src/downloadErrors.ts:7 | app/src/onboarding/DownloadBar.tsx:34 | app | occasional | b | download-damaged |
| `downloadErrorChecksum` | The downloaded file was damaged. Try again. | app/src/downloadErrors.ts:7 | app/src/onboarding/DownloadBar.tsx:34 | app | occasional | b | download-damaged |
| `boot-key:downloadFailed` | Download failed | app/src/boot/bootSequence.ts:181 | app/src/StartupScreen.tsx:88 | app | occasional | b | download-failed |
| `display:downloadErrors.ts#unmatched-download-text` | {passthrough: engine download error text when no pattern matches} | app/src/downloadErrors.ts:9 | app/src/onboarding/DownloadBar.tsx:34 | app | occasional | b | download-failed |
| `display:settings/useModelManager.ts#download-error` | {passthrough: download job error err.message (passes through downloadErrorText in PullProgress)} | app/src/settings/useModelManager.ts:180 | app/src/settings/useModelManager.ts:180 | app | occasional | b | download-failed |
| `display:settings/useModelManager.ts#model-remove-error` | {passthrough: thrown err.message from model delete/refresh} | app/src/settings/useModelManager.ts:259 | app/src/settings/useModelManager.ts:259 | app | occasional | b | download-failed |
| `download-text:(no match)` | {passthrough: engine download error text (downloadErrorText fallthrough)} | app/src/downloadErrors.ts:9 | app/src/onboarding/DownloadBar.tsx:34 | app | occasional | b | download-failed |
| `downloadFailed` | Download failed | app/src/boot/bootSequence.ts:181 | app/src/settings/PullProgress.tsx:25 | app | occasional | b | download-failed |
| `literal:llama#part-download` | Could not download {part} | app/src/llama.ts:794 | app/src/settings/useModelManager.ts:180 | app | occasional | b | download-failed |
| `literal:llama#remove` | Could not remove {name} | app/src/llama.ts:666 | app/src/settings/useModelManager.ts:273 | app | occasional | b | download-failed |
| `literal:llama#remove-removed` | Could not remove {name} | app/src/llama.ts:669 | app/src/settings/useModelManager.ts:273 | app | occasional | b | download-failed |
| `image-code:download-failed` | The image engine could not be downloaded: {reason} | app/src/ai/engineErrors.ts:137 | app/src/chat/ImageCard.tsx:137 | app | occasional | b | engine-install-failed |
| `imageErrorEngineDownload` | The image engine could not be downloaded: {reason} | app/src/ai/engineErrors.ts:137 | app/src/chat/ImageCard.tsx:137 | app | occasional | b | engine-install-failed |
| `attachment-reason:fileTooLarge` | file is too large | app/src/chat/attachments.ts:82 | app/src/chat/useChatSession.ts:509 | app | occasional | b | file-too-large |
| `fileTooLarge` | file is too large | app/src/chat/attachments.ts:82 | app/src/chat/useChatSession.ts:509 | app | occasional | b | file-too-large |
| `video-reason:fileTooLarge` | file is too large | app/src/chat/videoRef.ts:60 | app/src/chat/useChatSession.ts:379 | app | occasional | b | file-too-large |
| `videoTooLargeToPaste` | videos over 200MB must be attached with Add files | app/src/chat/useChatSession.ts:422 | app/src/chat/useChatSession.ts:422 | app | occasional | b | file-too-large |
| `attachment-reason:unsupportedFile` | unsupported file type | app/src/chat/attachments.ts:103 | app/src/chat/useChatSession.ts:417 | app | occasional | b | file-unreadable |
| `canvasCouldNotOpen` | This file cannot be edited here. | app/src/canvas/Canvas.tsx:114 | app/src/canvas/Canvas.tsx:114 | app | occasional | b | file-unreadable |
| `display:CreatedFiles.tsx#list-error` | {passthrough: window.draggy.listCreatedFiles error (outcome.error) or String(thrown)} | app/src/CreatedFiles.tsx:64 | app/src/CreatedFiles.tsx:180 | app | occasional | b | file-unreadable |
| `display:CreatedFiles.tsx#preview-error` | {passthrough: window.draggy file preview outcome.error shown as preview text} | app/src/CreatedFiles.tsx:116 | app/src/CreatedFiles.tsx:116 | app | occasional | b | file-unreadable |
| `display:canvas/Canvas.tsx#open-error` | {passthrough: window.draggy file open result.error (also :129, :166)} | app/src/canvas/Canvas.tsx:114 | app/src/canvas/Canvas.tsx:114 | app | occasional | b | file-unreadable |
| `display:chat/useChatSession.ts#parser-error` | {passthrough: file parser result.error (window.draggy file parse) for unsupported files} | app/src/chat/useChatSession.ts:450 | app/src/chat/useChatSession.ts:450 | app | occasional | b | file-unreadable |
| `display:chat/useChatSession.ts#reply-error` | {passthrough: reply.error from attachment reader when no reason key} | app/src/chat/useChatSession.ts:379 | app/src/chat/useChatSession.ts:379 | app | occasional | b | file-unreadable |
| `imageUnavailable` | Picture file missing or unreadable | app/src/chat/ImageCard.tsx:86 | app/src/chat/ImageCard.tsx:86 | app | occasional | b | file-unreadable |
| `imageWebUnavailable` | That picture could not be loaded | app/src/chat/AnswerImage.tsx:83 | app/src/chat/AnswerImage.tsx:83 | app | occasional | b | file-unreadable |
| `literal:useChatSession#read-file` | Could not read file | app/src/chat/useChatSession.ts:103 | unknown | app | occasional | b | file-unreadable |
| `previewUnavailable` | This file cannot be shown as text. | app/src/CreatedFiles.tsx:260 | app/src/CreatedFiles.tsx:260 | app | occasional | b | file-unreadable |
| `unreadableImage` | this image could not be read (it may be corrupted, empty, or in a format such as HEIC that is not supported) | app/src/chat/useChatSession.ts:433 | app/src/chat/useChatSession.ts:433 | app | occasional | b | file-unreadable |
| `unsupportedFile` | unsupported file type | app/src/chat/attachments.ts:103 | app/src/chat/useChatSession.ts:417 | app | occasional | b | file-unreadable |
| `download-text:os error 5\|access is denied\|permission denie` | Draggy can't write to the models folder. Check its permissions, then try again. | app/src/downloadErrors.ts:6 | app/src/onboarding/DownloadBar.tsx:34 | app | occasional | b | folder-not-writable |
| `downloadErrorAccess` | Draggy can't write to the models folder. Check its permissions, then try again. | app/src/downloadErrors.ts:6 | app/src/onboarding/DownloadBar.tsx:34 | app | occasional | b | folder-not-writable |
| `checksError` | Could not read the project files | app/src/app/useProjectChecks.ts:23 | app/src/settings/LintChecksSection.tsx:66 | app | occasional | b | git-command-failed |
| `display:diff/DiffPane.tsx#git-error` | {passthrough: window.draggy git result.error; thrown err.message at :147, :222} | app/src/diff/DiffPane.tsx:142 | app/src/diff/DiffPane.tsx:142 | app | occasional | b | git-command-failed |
| `display:diff/GitGraph.tsx#git-error` | {passthrough: window.draggy git log result.error; thrown err.message at :76} | app/src/diff/GitGraph.tsx:74 | app/src/diff/GitGraph.tsx:74 | app | occasional | b | git-command-failed |
| `gitSwitchFailed` | Could not switch branch | app/src/diff/DiffPane.tsx:215 | app/src/diff/DiffPane.tsx:215 | app | occasional | b | git-command-failed |
| `literal:useProjectChecks#read` | Could not read the project files. | app/src/app/useProjectChecks.ts:23 | unknown | app | occasional | b | git-command-failed |
| `display:chat/SandboxNotice.tsx#git-off-error` | {passthrough: fs error for unreadable git-off file in {error}} | app/src/chat/SandboxNotice.tsx:25 | app/src/chat/SandboxNotice.tsx:25 | app | occasional | b | git-turned-off |
| `sandbox-git-off:unreadable` | Draggy's git stays off: {file} could not be read ({error}). Remove that file to turn git back on. | app/src/chat/SandboxNotice.tsx:25 | app/src/chat/SandboxNotice.tsx:25 | app | occasional | b | git-turned-off |
| `sandboxGitOffUnreadable` | Draggy's git stays off: {file} could not be read ({error}). Remove that file to turn git back on. | app/src/chat/SandboxNotice.tsx:25 | app/src/chat/SandboxNotice.tsx:25 | app | occasional | b | git-turned-off |
| `hookFailedNotice` | A hook failed and was skipped: | app/src/agent/taskManager.ts:666 | app/src/agent/taskManager.ts:666 | app | occasional | b | hook-failed |
| `hooksChanged` | The file changed since you trusted it. Its hooks do not run until you trust it again. | app/src/settings/HooksPage.tsx:204 | app/src/settings/HooksPage.tsx:204 | app | occasional | b | hook-failed |
| `hooksSkipped` | Some entries are invalid and were skipped. | app/src/settings/HooksPage.tsx:207 | app/src/settings/HooksPage.tsx:207 | app | occasional | b | hook-failed |
| `hooksUntrusted` | Not trusted yet. These hooks do not run. | app/src/settings/HooksPage.tsx:205 | app/src/settings/HooksPage.tsx:205 | app | occasional | b | hook-failed |
| `hooksUntrustedNotice` | Project hooks were skipped because they are not trusted yet. Trust them in Settings > Code > Hooks. | app/src/agent/taskManager.ts:665 | app/src/agent/taskManager.ts:665 | app | occasional | b | hook-failed |
| `notice:hook#message` | {passthrough: hook failure notice: notice.message from hookRunner (also :99)} | app/src/agent/taskManager.ts:666 | app/src/agent/taskManager.ts:666 | app | occasional | b | hook-failed |
| `image-code:E_ENGINE_MISSING` | The image engine is not installed yet. Install it in Settings, under Models. | app/src/ai/engineErrors.ts:130 | app/src/chat/ImageCard.tsx:137 | app | occasional | b | image-setup-missing |
| `image-code:E_MODEL_MISSING` | No image model is downloaded yet. Pick one in Settings, under Models. | app/src/ai/engineErrors.ts:138 | app/src/chat/ImageCard.tsx:137 | app | occasional | b | image-setup-missing |
| `image-code:unsupported-platform` | No image engine is published for this system yet. | app/src/ai/engineErrors.ts:136 | app/src/chat/ImageCard.tsx:137 | app | occasional | b | image-setup-missing |
| `imageErrorNoEngine` | The image engine is not installed yet. Install it in Settings, under Models. | app/src/ai/engineErrors.ts:130 | app/src/chat/ImageCard.tsx:137 | app | occasional | b | image-setup-missing |
| `imageErrorNoModel` | No image model is downloaded yet. Pick one in Settings, under Models. | app/src/ai/engineErrors.ts:138 | app/src/chat/ImageCard.tsx:137 | app | occasional | b | image-setup-missing |
| `imageErrorUnsupportedPlatform` | No image engine is published for this system yet. | app/src/ai/engineErrors.ts:136 | app/src/chat/ImageCard.tsx:137 | app | occasional | b | image-setup-missing |
| `noKeystoreProviders` | This system has no keystore, so providers that need an API key cannot be switched on. | app/src/settings/ProvidersPage.tsx:78 | app/src/settings/ProvidersPage.tsx:78 | app | occasional | b | keystore-unavailable |
| `providerChangeFailed` | That could not be saved. Check the address and the key. | app/src/providers/ProviderRows.tsx:169 | app/src/providers/ProviderRows.tsx:919 | app | occasional | b | keystore-unavailable |
| `display:settings/LibraryPanel.tsx#error` | {passthrough: manager.error / result.error from embed model and indexing IPC} | app/src/settings/LibraryPanel.tsx:84 | app/src/settings/LibraryPanel.tsx:185 | app | occasional | b | library-indexing-failed |
| `embedModelFailed` | Could not prepare the embedding model. | app/src/settings/LibraryPanel.tsx:76 | app/src/settings/LibraryPanel.tsx:185 | app | occasional | b | library-indexing-failed |
| `indexingFailed` | Indexing failed. | app/src/settings/LibraryPanel.tsx:84 | app/src/settings/LibraryPanel.tsx:185 | app | occasional | b | library-indexing-failed |
| `couldNotAddServer` | Could not add server | app/src/settings/McpPanel.tsx:254 | app/src/settings/McpPanel.tsx:254 | app | occasional | b | mcp-server-failed |
| `display:extensions/RemoteServers.tsx#save-error` | {passthrough: window.draggy remote server save error (saved.error); rendered via problem prop} | app/src/extensions/RemoteServers.tsx:67 | app/src/extensions/RemoteServers.tsx:67 | app | occasional | b | mcp-server-failed |
| `display:settings/McpPanel.tsx#add-error` | {passthrough: MCP add IPC saved.error; also :273 local server} | app/src/settings/McpPanel.tsx:254 | app/src/settings/McpPanel.tsx:494 | app | occasional | b | mcp-server-failed |
| `serverFailed` | Failed to start | app/src/settings/McpPanel.tsx:98 | app/src/settings/McpPanel.tsx:98 | app | occasional | b | mcp-server-failed |
| `signInFailed` | Sign-in did not finish. | app/src/providers/ProviderRows.tsx:338 | app/src/providers/ProviderRows.tsx:338 | app | occasional | b | mcp-sign-in-failed |
| `micBlocked` | Mic blocked | app/src/TalkScreen.tsx:274 | app/src/TalkScreen.tsx:274 | app | occasional | b | microphone-blocked |
| `micBlockedWindows` | Draggy can't use the microphone. Allow it in Settings > Privacy & security > Microphone, then try again. | app/src/TalkScreen.tsx:319 | app/src/TalkScreen.tsx:319 | app | occasional | b | microphone-blocked |
| `micUnavailable` | Microphone unavailable | app/src/chat/useChatSession.ts:281 | app/src/chat/useChatSession.ts:281 | app | occasional | b | microphone-blocked |
| `literal:llama#hf-not-found` | Could not find {reference} on Hugging Face. | app/src/llama.ts:722 | app/src/boot/bootSequence.ts:194 | app | occasional | b | model-not-found |
| `boot-key:noInternetConnection` | No internet connection detected. Please connect to download the AI model. | app/src/boot/bootSequence.ts:239 | app/src/StartupScreen.tsx:88 | app | occasional | b | offline |
| `browserLoadFailed` | This page could not be loaded. | app/src/browser/BrowserPane.tsx:80 | app/src/browser/BrowserPane.tsx:80 | app | occasional | b | offline |
| `browserOffline` | You appear to be offline. | app/src/browser/BrowserPane.tsx:80 | app/src/browser/BrowserPane.tsx:80 | app | occasional | b | offline |
| `noInternetConnection` | No internet connection detected. Please connect to download the AI model. | app/src/boot/bootSequence.ts:239 | app/src/StartupScreen.tsx:88 | app | occasional | b | offline |
| `onbOffline` | Hugging Face can't be reached, so no model can be downloaded yet. | app/src/onboarding/steps/Choice.tsx:70 | app/src/onboarding/steps/Choice.tsx:70 | app | occasional | b | offline |
| `rewind-kind:apply` | The rewind stopped partway. Files already restored stay restored. | app/src/chat/RewindDialog.tsx:117 | app/src/chat/RewindDialog.tsx:117 | app | occasional | b | rewind-failed |
| `rewind-kind:check` | The files could not be checked, so nothing was changed. | app/src/chat/RewindDialog.tsx:114 | app/src/chat/RewindDialog.tsx:114 | app | occasional | b | rewind-failed |
| `rewindCheckFailed` | The files could not be checked, so nothing was changed. | app/src/chat/RewindDialog.tsx:114 | app/src/chat/RewindDialog.tsx:114 | app | occasional | b | rewind-failed |
| `rewindFailed` | The rewind stopped partway. Files already restored stay restored. | app/src/chat/RewindDialog.tsx:117 | app/src/chat/RewindDialog.tsx:117 | app | occasional | b | rewind-failed |
| `rewindMovedAway` | The moved file is no longer there. | app/src/chat/RewindDialog.tsx:61 | app/src/chat/RewindDialog.tsx:61 | app | occasional | b | rewind-failed |
| `routineRunFailed` | The routine did not finish. | app/src/app/useBackgroundChats.ts:104 | app/src/app/useBackgroundChats.ts:104 | app | occasional | b | routine-failed |
| `display:chat/SandboxNotice.tsx#boot-failure` | {passthrough: window.draggy sandbox boot answer.error (app/sandbox.ts:119)} | app/src/chat/SandboxNotice.tsx:60 | app/src/chat/SandboxNotice.tsx:60 | app | occasional | b | sandbox-did-not-start |
| `sandboxBootFailed` | The sandbox VM did not start: | app/src/chat/SandboxNotice.tsx:60 | app/src/chat/SandboxNotice.tsx:60 | app | occasional | b | sandbox-did-not-start |
| `sandbox-reason:kvmDenied` | your user cannot open /dev/kvm. Add yourself to the kvm group, then sign in again. | app/src/chat/SandboxNotice.tsx:11 | app/src/chat/SandboxNotice.tsx:67 | app | occasional | b | sandbox-kvm-permission |
| `sandboxUnavailableKvmDenied` | your user cannot open /dev/kvm. Add yourself to the kvm group, then sign in again. | app/src/chat/SandboxNotice.tsx:11 | app/src/chat/SandboxNotice.tsx:67 | app | occasional | b | sandbox-kvm-permission |
| `sandbox-reason:missing` | it is not downloaded yet ({size} MB). | app/src/chat/SandboxNotice.tsx:66 | app/src/chat/SandboxNotice.tsx:67 | app | occasional | b | sandbox-not-installed |
| `sandbox-reason:noLauncher` | the sandbox launcher is missing from this install. | app/src/chat/SandboxNotice.tsx:12 | app/src/chat/SandboxNotice.tsx:67 | app | occasional | b | sandbox-not-installed |
| `sandbox-reason:noLibkrun` | libkrun is missing from this install. | app/src/chat/SandboxNotice.tsx:13 | app/src/chat/SandboxNotice.tsx:67 | app | occasional | b | sandbox-not-installed |
| `sandbox-reason:noZstd` | zstd, which unpacks the download, is not installed. Install the zstd package first. | app/src/chat/SandboxNotice.tsx:14 | app/src/chat/SandboxNotice.tsx:67 | app | occasional | b | sandbox-not-installed |
| `sandboxMissing` | it is not downloaded yet ({size} MB). | app/src/chat/SandboxNotice.tsx:66 | app/src/chat/SandboxNotice.tsx:67 | app | occasional | b | sandbox-not-installed |
| `sandboxUnavailableNoLauncher` | the sandbox launcher is missing from this install. | app/src/chat/SandboxNotice.tsx:12 | app/src/chat/SandboxNotice.tsx:67 | app | occasional | b | sandbox-not-installed |
| `sandboxUnavailableNoLibkrun` | libkrun is missing from this install. | app/src/chat/SandboxNotice.tsx:13 | app/src/chat/SandboxNotice.tsx:67 | app | occasional | b | sandbox-not-installed |
| `sandboxUnavailableNoZstd` | zstd, which unpacks the download, is not installed. Install the zstd package first. | app/src/chat/SandboxNotice.tsx:14 | app/src/chat/SandboxNotice.tsx:67 | app | occasional | b | sandbox-not-installed |
| `display:chat/SandboxNotice.tsx#install-failure` | {passthrough: sandbox install answer.error or String(thrown) (app/sandbox.ts:64,67)} | app/src/chat/SandboxNotice.tsx:84 | app/src/chat/SandboxNotice.tsx:84 | app | occasional | b | sandbox-setup-failed |
| `sandboxSetupFailed` | Setup failed: | app/src/chat/SandboxNotice.tsx:84 | app/src/chat/SandboxNotice.tsx:84 | app | occasional | b | sandbox-setup-failed |
| `sandbox-reason:arch` | this processor is not supported. | app/src/chat/SandboxNotice.tsx:9 | app/src/chat/SandboxNotice.tsx:67 | app | occasional | b | sandbox-unsupported-system |
| `sandboxUnavailableArch` | this processor is not supported. | app/src/chat/SandboxNotice.tsx:9 | app/src/chat/SandboxNotice.tsx:67 | app | occasional | b | sandbox-unsupported-system |
| `sandbox-reason:noKvm` | /dev/kvm is missing. Turn on virtualization in the firmware settings. | app/src/chat/SandboxNotice.tsx:10 | app/src/chat/SandboxNotice.tsx:67 | app | occasional | b | sandbox-virtualization-off |
| `sandboxUnavailableNoKvm` | /dev/kvm is missing. Turn on virtualization in the firmware settings. | app/src/chat/SandboxNotice.tsx:10 | app/src/chat/SandboxNotice.tsx:67 | app | occasional | b | sandbox-virtualization-off |
| `display:app/AppShell.tsx#export-error` | {passthrough: window.draggy exportSession rejection String(error)} | app/src/app/AppShell.tsx:1577 | app/src/app/AppShell.tsx:1577 | app | occasional | b | save-failed |
| `display:app/AppShell.tsx#storage-warning-files` | {passthrough: window.draggy.files.write result.error (also revert at :558)} | app/src/app/AppShell.tsx:482 | app/src/app/AppShell.tsx:483 | app | occasional | b | save-failed |
| `display:extensions/SkillEditor.tsx#save-error` | {passthrough: window.draggy skill save result.error} | app/src/extensions/SkillEditor.tsx:38 | app/src/extensions/SkillEditor.tsx:77 | app | occasional | b | save-failed |
| `literal:transcriptExport#failed` | Failed: {error or 'unknown error'} | app/src/chat/transcriptExport.ts:175 | unknown | app | occasional | b | save-failed |
| `literal:useSessions#save` | Could not save this conversation: {reason} | app/src/app/useSessions.ts:75 | app/src/app/useSessions.ts:73 | app | occasional | b | save-failed |
| `memorySaveFailed` | Could not save. | app/src/project/MemoryEditor.tsx:90 | app/src/project/MemoryEditor.tsx:108 | app | occasional | b | save-failed |
| `skillSaveFailed` | The skill could not be saved. | app/src/extensions/SkillEditor.tsx:38 | app/src/extensions/SkillEditor.tsx:77 | app | occasional | b | save-failed |
| `undoFailed` | That change could not be undone | app/src/app/AppShell.tsx:482 | app/src/app/AppShell.tsx:483 | app | occasional | b | save-failed |
| `display:TalkScreen.tsx#error-text` | {passthrough: String(error.message) of voice conversation failure} | app/src/TalkScreen.tsx:169 | app/src/TalkScreen.tsx:326 | app | occasional | b | speech-recognition-failed |
| `display:chat/useChatSession.ts#voice-transcription` | {passthrough: err.message from voice transcription (file errors list)} | app/src/chat/useChatSession.ts:267 | app/src/chat/useChatSession.ts:267 | app | occasional | b | speech-recognition-failed |
| `literal:speechPipeline#stage` | Speech recognition failed at {stage}: {cause} | app/src/speechPipeline.ts:25 | unknown | app | occasional | b | speech-recognition-failed |
| `literal:speechWorker#not-ready` | Speech engine is not ready | app/src/speechWorker.ts:122 | unknown | app | occasional | b | speech-recognition-failed |
| `literal:speechWorker#read` | {file} could not be read ({status}) | app/src/speechWorker.ts:102 | unknown | app | occasional | b | speech-recognition-failed |
| `literal:talkModel#not-in-folder` | {label} was downloaded but is not in the models folder. | app/src/voice/talkModel.ts:141 | app/src/TalkScreen.tsx:169 | app | occasional | b | speech-recognition-failed |
| `literal:vad#timeout` | The speech detector took too long to start | app/src/voice/vad.ts:106 | unknown | app | occasional | b | speech-recognition-failed |
| `literal:vadWorker#download` | Could not download the speech detector ({status}) | app/src/voice/vadWorker.ts:50 | unknown | app | occasional | b | speech-recognition-failed |
| `errorKindBudget` | Your spending limit is reached, so this reply was not sent. | app/src/chat/AssistantTurn.tsx:44 | app/src/chat/AssistantTurn.tsx:139 | app | occasional | b | spending-limit-reached |
| `turn-error-kind:budget` | Your spending limit is reached, so this reply was not sent. | app/src/chat/AssistantTurn.tsx:44 | app/src/chat/AssistantTurn.tsx:139 | app | occasional | b | spending-limit-reached |
| `boot-key:(non-BootError)` | (error.message or initializationFailed) | app/src/boot/bootSequence.ts:51 | app/src/StartupScreen.tsx:88 | app | occasional | b | startup-failed |
| `display:StartupScreen.tsx#message` | {passthrough: boot/bootSequence.ts:51 Error.message or BootError detail} | app/src/StartupScreen.tsx:112 | app/src/StartupScreen.tsx:88 | app | occasional | b | startup-failed |
| `display:boot/bootSequence.ts#error-message` | {passthrough: non-BootError Error.message from any startup step} | app/src/boot/bootSequence.ts:51 | app/src/StartupScreen.tsx:88 | app | occasional | b | startup-failed |
| `initializationFailed` | Initialization failed. | app/src/boot/bootSequence.ts:51 | app/src/StartupScreen.tsx:88 | app | occasional | b | startup-failed |
| `startupFailed` | Draggy could not start | app/src/StartupScreen.tsx:110 | app/src/StartupScreen.tsx:110 | app | occasional | b | startup-failed |
| `telegramLocked` | Too many wrong codes. Pairing is locked for {minutes} min. | app/src/extensions/TelegramPanel.tsx:144 | app/src/extensions/TelegramPanel.tsx:144 | app | occasional | b | telegram-pairing-failed |
| `terminalFailed` | The terminal did not start. | app/src/terminal/useShellTabs.ts:38 | app/src/terminal/useShellTabs.ts:38 | app | occasional | b | terminal-unavailable |
| `terminalUnavailable` | The terminal is not available on this computer. | app/src/terminal/useShellTabs.ts:38 | app/src/terminal/useShellTabs.ts:38 | app | occasional | b | terminal-unavailable |
| `compactFailed` | Compaction failed. The conversation is unchanged. | app/src/chat/useChatSession.ts:291 | app/src/chat/useChatSession.ts:291 | app | occasional | b | unexpected-error |
| `diagCrashNotice` | Draggy closed unexpectedly last time. The logs hold the reason. | app/src/CrashNotice.tsx:21 | app/src/CrashNotice.tsx:21 | app | occasional | b | unexpected-error |
| `diagExportFailed` | Could not build the zip. | app/src/settings/DiagnosticsPage.tsx:326 | app/src/settings/DiagnosticsPage.tsx:326 | app | occasional | b | unexpected-error |
| `diagLoadFailed` | Could not read the log. | app/src/settings/DiagnosticsPage.tsx:207 | app/src/settings/DiagnosticsPage.tsx:207 | app | occasional | b | unexpected-error |
| `diagPreviewFailed` | Could not list the files. | app/src/settings/DiagnosticsPage.tsx:347 | app/src/settings/DiagnosticsPage.tsx:347 | app | occasional | b | unexpected-error |
| `display:chat/AssistantTurn.tsx#error-markdown` | {passthrough: turn error text from agent/taskManager.ts:872} | app/src/chat/AssistantTurn.tsx:466 | app/src/chat/AssistantTurn.tsx:466 | app | common | b | unexpected-error |
| `display:chat/AssistantTurn.tsx#friendly-detail` | {passthrough: engineFailure output in errorMessage} | app/src/chat/AssistantTurn.tsx:457 | app/src/chat/AssistantTurn.tsx:457 | app | common | b | unexpected-error |
| `display:chat/ImageCard.tsx#info-error` | {passthrough: image job error (info.error), raw when not mapped by imageFailure} | app/src/chat/ImageCard.tsx:137 | app/src/chat/ImageCard.tsx:137 | app | occasional | b | unexpected-error |
| `display:chat/MermaidBlock.tsx#error` | {passthrough: mermaid render error text after mermaidError prefix} | app/src/chat/MermaidBlock.tsx:122 | app/src/chat/MermaidBlock.tsx:122 | app | occasional | b | unexpected-error |
| `display:chat/TaskNotice.tsx#note-body` | {passthrough: msg.content of background-task note, incl. task output} | app/src/chat/TaskNotice.tsx:37 | app/src/chat/TaskNotice.tsx:37 | app | occasional | b | unexpected-error |
| `imageErrorFailed` | The image engine could not draw this: {reason} | app/src/ai/engineErrors.ts:156 | app/src/chat/ImageCard.tsx:137 | app | occasional | b | unexpected-error |
| `importFailed` | The import failed. | app/src/extensions/ImportTab.tsx:221 | app/src/extensions/ImportTab.tsx:221 | app | occasional | b | unexpected-error |
| `literal:taskManager#fallback` | Error generating response. | app/src/agent/taskManager.ts:872 | app/src/chat/AssistantTurn.tsx:466 | app | occasional | b | unexpected-error |
| `turn-classify:unknown` | (no match: raw error text shown) | app/src/agent/turnHistory.ts:195 | app/src/chat/AssistantTurn.tsx:466 | app | common | b | unexpected-error |
| `splash-phase:failed` | Update didn’t finish. Trying again next launch | app/src/splash/splashView.ts:32 | app/src/splash/SplashScreen.tsx:76 | app | occasional | b | update-failed |
| `splashFailed` | Update didn’t finish. Trying again next launch | app/src/splash/splashView.ts:32 | app/src/splash/splashView.ts:32 | app | occasional | b | update-failed |
| `updateCheckFailed` | The check failed. Try again later. | app/src/settings/GeneralPages.tsx:189 | app/src/settings/GeneralPages.tsx:189 | app | occasional | b | update-failed |
| `display:chat/VideoAttachment.tsx#index-error` | {passthrough: video index error text in title attribute (tooltip)} | app/src/chat/VideoAttachment.tsx:210 | app/src/chat/VideoAttachment.tsx:210 | app | occasional | b | video-failed |
| `ffmpegMissing` | video support is missing its ffmpeg component; reinstall Draggy | app/src/chat/videoRef.ts:54 | app/src/chat/useChatSession.ts:379 | app | occasional | b | video-failed |
| `video-reason:ffmpegMissing` | video support is missing its ffmpeg component; reinstall Draggy | app/src/chat/videoRef.ts:54 | app/src/chat/useChatSession.ts:379 | app | occasional | b | video-failed |
| `videoIndexFailed` | Could not index this video | app/src/chat/VideoAttachment.tsx:210 | app/src/chat/VideoAttachment.tsx:210 | app | occasional | b | video-failed |
| `literal:neuralVoice#timeout` | The neural voice took too long to start | app/src/voice/neuralVoice.ts:166 | app/src/TalkScreen.tsx:169 | app | occasional | b | voice-output-unavailable |
| `literal:supertonic#download` | Could not download {path} ({status}) | app/src/voice/supertonicWorker.ts:97 | unknown | app | occasional | b | voice-output-unavailable |
| `literal:supertonic#not-ready` | The voice is not ready yet | app/src/voice/supertonicWorker.ts:193 | unknown | app | occasional | b | voice-output-unavailable |
| `literal:supertonic#unknown-voice` | Unknown voice {voice} | app/src/voice/supertonicWorker.ts:175 | unknown | app | occasional | b | voice-output-unavailable |
| `naturalVoiceUnavailable` | The natural voice does not speak this language yet. | app/src/settings/ChatPages.tsx:323 | app/src/settings/ChatPages.tsx:323 | app | occasional | b | voice-output-unavailable |
| `voiceOutputUnavailable` | No speech voices are installed on this system | app/src/TalkScreen.tsx:152 | app/src/TalkScreen.tsx:330 | app | occasional | b | voice-output-unavailable |
| `turn-classify:budget` | (classification only; shown via turn-error-kind:budget) | app/src/agent/turnHistory.ts:188 | app/src/chat/AssistantTurn.tsx:139 | app | occasional | b-x | classification step, the message is listed under its key |
| `compactLimitInvalid` | Give a number of tokens of at least 1k, like 20k, or auto. | app/src/settings/CompactLimitField.tsx:76 | app/src/settings/CompactLimitField.tsx:76 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `hooksBadRegex` | The pattern is not a valid regular expression. | app/src/settings/HooksPage.tsx:126 | app/src/settings/HooksPage.tsx:126 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `image-code:E_BUSY` | The image engine is busy. Try again in a moment. | app/src/ai/engineErrors.ts:140 | app/src/chat/ImageCard.tsx:137 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `image-code:E_EXISTS` | {path} already exists. Add --overwrite to replace it, or --to with another path. | app/src/ai/engineErrors.ts:141 | app/src/chat/ImageCard.tsx:137 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `image-code:E_INIT_IMAGE` | The starting image could not be read: {reason} | app/src/ai/engineErrors.ts:144 | app/src/chat/ImageCard.tsx:137 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `image-code:E_LORA` | There is no LoRA called {name}. Put LoRA files in the loras folder inside the image models folder. | app/src/ai/engineErrors.ts:143 | app/src/chat/ImageCard.tsx:137 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `image-code:E_PATH` | That path cannot be used: {reason} | app/src/ai/engineErrors.ts:142 | app/src/chat/ImageCard.tsx:137 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `imageErrorBusy` | The image engine is busy. Try again in a moment. | app/src/ai/engineErrors.ts:140 | app/src/chat/ImageCard.tsx:137 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `imageErrorExists` | {path} already exists. Add --overwrite to replace it, or --to with another path. | app/src/ai/engineErrors.ts:141 | app/src/chat/ImageCard.tsx:137 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `imageErrorLora` | There is no LoRA called {name}. Put LoRA files in the loras folder inside the image models folder. | app/src/ai/engineErrors.ts:143 | app/src/chat/ImageCard.tsx:137 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `imageErrorPath` | That path cannot be used: {reason} | app/src/ai/engineErrors.ts:142 | app/src/chat/ImageCard.tsx:137 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `imageErrorStartImage` | The starting image could not be read: {reason} | app/src/ai/engineErrors.ts:144 | app/src/chat/ImageCard.tsx:137 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `import-note:invalid` | Not a valid skill file | app/src/extensions/ImportTab.tsx:35 | app/src/extensions/ImportTab.tsx:35 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `import-note:noCommandFolder` | Draggy has no user command folder, so this is skipped | app/src/extensions/ImportTab.tsx:36 | app/src/extensions/ImportTab.tsx:36 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `import-note:unsupported` | Only npm and https servers can be imported | app/src/extensions/ImportTab.tsx:38 | app/src/extensions/ImportTab.tsx:38 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `import-note:unsupportedServer` | Only npm and https servers can be imported | app/src/extensions/ImportTab.tsx:37 | app/src/extensions/ImportTab.tsx:37 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `import-reason:badName` | Invalid name | app/src/extensions/ImportTab.tsx:41 | app/src/extensions/ImportTab.tsx:41 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `import-reason:copyFailed` | Could not copy | app/src/extensions/ImportTab.tsx:42 | app/src/extensions/ImportTab.tsx:42 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `import-reason:gone` | No longer found | app/src/extensions/ImportTab.tsx:43 | app/src/extensions/ImportTab.tsx:43 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `importNoteInvalid` | Not a valid skill file | app/src/extensions/ImportTab.tsx:35 | app/src/extensions/ImportTab.tsx:35 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `importReasonBadName` | Invalid name | app/src/extensions/ImportTab.tsx:41 | app/src/extensions/ImportTab.tsx:41 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `importReasonCopy` | Could not copy | app/src/extensions/ImportTab.tsx:42 | app/src/extensions/ImportTab.tsx:42 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `importReasonGone` | No longer found | app/src/extensions/ImportTab.tsx:43 | app/src/extensions/ImportTab.tsx:43 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `literal:agentLoop#context-window` | The engine serves a {n}-token window. | app/src/agent/agentLoop.ts:1733 | app/src/chat/AssistantTurn.tsx:466 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `literal:agentLoop#no-response` | No response | app/src/agent/agentLoop.ts:1817 | app/src/chat/AssistantTurn.tsx:466 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `literal:autoMemory#empty` | The note was empty. | app/src/project/autoMemory.ts:72 | app/src/project/MemoryEditor.tsx:108 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `literal:autoMemory#line-error` | Line {n}: {cleaned.error} | app/src/project/autoMemory.ts:118 | app/src/project/MemoryEditor.tsx:108 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `literal:autoMemory#no-id` | No note with id {id} in this scope. | app/src/project/autoMemory.ts:145 | app/src/project/MemoryEditor.tsx:108 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `literal:autoMemory#not-note` | Line {n} is not a note. Start it with a dash. | app/src/project/autoMemory.ts:108 | app/src/project/MemoryEditor.tsx:108 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `literal:autoMemory#scope-full` | This scope is full. Remove or merge a note first. | app/src/project/autoMemory.ts:124 | app/src/project/MemoryEditor.tsx:108 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `literal:autoMemory#scope-max` | This scope already holds {MAX} notes. Remove one first. | app/src/project/autoMemory.ts:135 | app/src/project/MemoryEditor.tsx:108 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `literal:autoMemory#secret` | That looks like a secret. Notes must not hold passwords, keys or tokens. | app/src/project/autoMemory.ts:75 | app/src/project/MemoryEditor.tsx:108 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `literal:imageJob#cancelled` | Cancelled | app/src/images/imageJob.ts:11 | app/src/chat/ImageCard.tsx:137 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `literal:mermaid#cancelled` | Render cancelled | app/src/chat/mermaid.ts:131 | app/src/chat/MermaidBlock.tsx:122 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `literal:mermaid#render-failed` | render failed | app/src/chat/mermaid.ts:216 | app/src/chat/MermaidBlock.tsx:122 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `literal:mermaid#too-large` | Diagram is too large | app/src/chat/mermaid.ts:139 | app/src/chat/MermaidBlock.tsx:122 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `literal:mermaid#unsafe` | Diagram contains unsafe markup | app/src/chat/mermaid.ts:164 | app/src/chat/MermaidBlock.tsx:122 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `mermaidActionFailed` | Could not complete that action. | app/src/chat/MermaidBlock.tsx:117 | app/src/chat/MermaidBlock.tsx:117 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `mermaidError` | Diagram has a syntax error | app/src/chat/MermaidBlock.tsx:122 | app/src/chat/MermaidBlock.tsx:122 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `routineBadSchedule` | Draggy cannot read this schedule | app/src/settings/RoutinesPage.tsx:128 | app/src/settings/RoutinesPage.tsx:128 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `skillDraftFailed` | The model did not return a usable draft. | app/src/chat/SkillDraftCard.tsx:58 | app/src/chat/SkillDraftCard.tsx:58 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `workFailed_one` | {n} failed | unknown | unknown | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `workFailed_other` | {n} failed | unknown | unknown | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `basicDetectorHint` | The neural speech detector did not load, so a simpler one is in use. | app/src/TalkScreen.tsx:376 | app/src/TalkScreen.tsx:376 | app | occasional | b-x | notice that already says what happened and what to do; no fa |
| `compactsWindowUnknown` | The provider does not say how big its window is, so set a limit with /compact-limit | app/src/chat/ContextWheel.tsx:251 | app/src/chat/ContextWheel.tsx:251 | app | occasional | b-x | notice that already says what happened and what to do; no fa |
| `mcpUnavailable` | Extensions are not available in this build. | app/src/settings/McpPanel.tsx:293 | app/src/settings/McpPanel.tsx:293 | app | occasional | b-x | notice that already says what happened and what to do; no fa |
| `outsideDesktop` | App is running outside the desktop app. | app/src/StartupScreen.tsx:80 | app/src/StartupScreen.tsx:112 | app | occasional | b-x | notice that already says what happened and what to do; no fa |
| `providerRetrying` | Busy right now. Trying again in {seconds} s ({attempt} of {of})... | app/src/chat/WorkBlock.tsx:354 | app/src/chat/WorkBlock.tsx:354 | app | occasional | b-x | notice that already says what happened and what to do; no fa |
| `researchReportGone` | The chat that held this report is gone. The notes below are kept. | app/src/settings/ResearchPage.tsx:121 | app/src/settings/ResearchPage.tsx:121 | app | occasional | b-x | notice that already says what happened and what to do; no fa |
| `researchRunNoNotes` | No sourced notes were kept. The answer below is not backed by any source. | app/src/chat/ResearchRunCard.tsx:130 | app/src/chat/ResearchRunCard.tsx:130 | app | occasional | b-x | notice that already says what happened and what to do; no fa |
| `rewindBlockedWarning` | Some changes can no longer be undone, so the rewind is not available. Nothing was changed. | app/src/chat/RewindDialog.tsx:167 | app/src/chat/RewindDialog.tsx:167 | app | occasional | b-x | notice that already says what happened and what to do; no fa |
| `rewindOverwriteWarning` | Some files were edited outside the chat since. Rewinding overwrites those edits. | app/src/chat/RewindDialog.tsx:166 | app/src/chat/RewindDialog.tsx:166 | app | occasional | b-x | notice that already says what happened and what to do; no fa |
| `routineModeNote` | A routine runs with nobody to approve anything, so a step that needs approval is refused. Accept edits is the usual choice. | app/src/settings/RoutinesPage.tsx:227 | app/src/settings/RoutinesPage.tsx:227 | app | occasional | b-x | notice that already says what happened and what to do; no fa |
| `sandboxFallback` | Each command asks before it runs, because the sandbox VM cannot start here: | app/src/chat/SandboxNotice.tsx:70 | app/src/chat/SandboxNotice.tsx:70 | app | occasional | b-x | notice that already says what happened and what to do; no fa |
| `sandboxFallbackYolo` | Commands run on this computer without asking. The sandbox VM cannot start here: | app/src/chat/SandboxNotice.tsx:70 | app/src/chat/SandboxNotice.tsx:70 | app | occasional | b-x | notice that already says what happened and what to do; no fa |
| `telegramUnavailable` | Telegram is only available in the desktop app. | app/src/extensions/TelegramPanel.tsx:46 | app/src/extensions/TelegramPanel.tsx:46 | app | occasional | b-x | notice that already says what happened and what to do; no fa |
| `thinkingNotSupported` | does not support thinking, so it is turned off. | app/src/chat/Composer.tsx:830 | app/src/chat/Composer.tsx:830 | app | occasional | b-x | notice that already says what happened and what to do; no fa |
| `toolsNotNative` | does not support tools, so web search and commands are turned off. | app/src/chat/Composer.tsx:465 | app/src/chat/Composer.tsx:465 | app | occasional | b-x | notice that already says what happened and what to do; no fa |
| `turnRetrying` | Retrying ({n}/{max})… | app/src/agent/taskManager.ts:772 | app/src/agent/taskManager.ts:772 | app | occasional | b-x | notice that already says what happened and what to do; no fa |
| `voiceFellBack` | The cloud voice was unavailable, so the local voice is speaking. | app/src/TalkScreen.tsx:362 | app/src/TalkScreen.tsx:362 | app | occasional | b-x | notice that already says what happened and what to do; no fa |
| `display:settings/PricesGroup.tsx#price-error` | {passthrough: window.draggy price update error (falls back to priceUpdateFailed)} | app/src/settings/PricesGroup.tsx:46 | app/src/settings/PricesGroup.tsx:46 | app | occasional | b-x | prices keep the last good list and say so; nothing to fix |
| `priceUpdateFailed` | The update failed. The previous prices stay in use. | app/src/settings/PricesGroup.tsx:46 | app/src/settings/PricesGroup.tsx:46 | app | occasional | b-x | prices keep the last good list and say so; nothing to fix |
| `backgroundTaskFailed` | Background task failed | app/src/chat/TaskNotice.tsx:28 | app/src/chat/TaskNotice.tsx:28 | app | occasional | b-x | status label next to an item; the cause, if any, is shown in |
| `citeNotVerified` | Quote not checked | app/src/chat/CiteChip.tsx:47 | app/src/chat/CiteChip.tsx:47 | app | occasional | b-x | status label next to an item; the cause, if any, is shown in |
| `ended-task:failed` | failed | app/src/tools/tasks.ts:80 | app/src/chat/TaskNotice.tsx:28 | app | occasional | b-x | status label next to an item; the cause, if any, is shown in |
| `ended-task:failed-code` | failed with exit code {code} | app/src/tools/tasks.ts:79 | app/src/chat/TaskNotice.tsx:28 | app | occasional | b-x | status label next to an item; the cause, if any, is shown in |
| `imageInterrupted` | Stopped when Draggy closed | app/src/chat/ImageCard.tsx:86 | app/src/chat/ImageCard.tsx:86 | app | occasional | b-x | status label next to an item; the cause, if any, is shown in |
| `imageStepFailed` | Image failed | app/src/chat/ImageCard.tsx:81 | app/src/chat/ImageCard.tsx:81 | app | occasional | b-x | status label next to an item; the cause, if any, is shown in |
| `modelUnavailable` | {model} (unavailable) | app/src/providers/modelOptions.ts:41 | app/src/providers/modelOptions.ts:41 | app | occasional | b-x | status label next to an item; the cause, if any, is shown in |
| `replyInterrupted` | Interrupted when Draggy closed | app/src/chat/AssistantTurn.tsx:521 | app/src/chat/AssistantTurn.tsx:521 | app | occasional | b-x | status label next to an item; the cause, if any, is shown in |
| `research-status:blocked` | Blocked | app/src/chat/ResearchRunCard.tsx:22 | app/src/chat/ResearchRunCard.tsx:22 | app | occasional | b-x | status label next to an item; the cause, if any, is shown in |
| `research-status:failed` | Failed | app/src/chat/ResearchRunCard.tsx:23 | app/src/chat/ResearchRunCard.tsx:23 | app | occasional | b-x | status label next to an item; the cause, if any, is shown in |
| `researchQuoteMissing` | not found on the page | app/src/chat/ResearchReadRow.tsx:29 | app/src/chat/ResearchReadRow.tsx:29 | app | occasional | b-x | status label next to an item; the cause, if any, is shown in |
| `researchRunFailed` | {n} failed | app/src/chat/ResearchRunCard.tsx:183 | app/src/chat/ResearchRunCard.tsx:183 | app | occasional | b-x | status label next to an item; the cause, if any, is shown in |
| `researchStatusBlocked` | Blocked | app/src/chat/ResearchRunCard.tsx:22 | app/src/chat/ResearchRunCard.tsx:22 | app | occasional | b-x | status label next to an item; the cause, if any, is shown in |
| `researchStatusFailed` | Failed | app/src/chat/ResearchRunCard.tsx:23 | app/src/chat/ResearchRunCard.tsx:23 | app | occasional | b-x | status label next to an item; the cause, if any, is shown in |
| `rewindBlocked` | Cannot be undone | app/src/chat/RewindDialog.tsx:157 | app/src/chat/RewindDialog.tsx:157 | app | occasional | b-x | status label next to an item; the cause, if any, is shown in |
| `rewindChangedOutside` | Edited outside the chat | app/src/chat/RewindDialog.tsx:160 | app/src/chat/RewindDialog.tsx:160 | app | occasional | b-x | status label next to an item; the cause, if any, is shown in |
| `routineFailed` | Failed | app/src/settings/RoutinesPage.tsx:107 | app/src/settings/RoutinesPage.tsx:107 | app | occasional | b-x | status label next to an item; the cause, if any, is shown in |
| `serverNotRunning` | not running | app/src/providers/ProviderRows.tsx:166 | app/src/providers/ProviderRows.tsx:166 | app | occasional | b-x | status label next to an item; the cause, if any, is shown in |
| `stepFailed` | Failed | app/src/chat/WorkBlock.tsx:603 | app/src/chat/WorkBlock.tsx:603 | app | occasional | b-x | status label next to an item; the cause, if any, is shown in |
| `steps:failed-meta` | Failed | app/src/chat/WorkBlock.tsx:603 | app/src/chat/WorkBlock.tsx:603 | app | occasional | b-x | status label next to an item; the cause, if any, is shown in |
| `subagent-status:failed` | Subagent failed | app/src/chat/SubagentCard.tsx:13 | app/src/chat/SubagentCard.tsx:13 | app | occasional | b-x | status label next to an item; the cause, if any, is shown in |
| `subagentFailed` | Subagent failed | app/src/chat/SubagentCard.tsx:13 | app/src/chat/SubagentCard.tsx:13 | app | occasional | b-x | status label next to an item; the cause, if any, is shown in |
| `task-status:failed` | failed | app/src/terminal/TasksView.tsx:14 | app/src/terminal/TasksView.tsx:14 | app | occasional | b-x | status label next to an item; the cause, if any, is shown in |
| `taskStatusFailed` | failed | app/src/terminal/TasksView.tsx:14 | app/src/terminal/TasksView.tsx:14 | app | occasional | b-x | status label next to an item; the cause, if any, is shown in |
| `tasksFailedLabel` | failed | app/src/chat/TaskChip.tsx:23 | app/src/chat/TaskChip.tsx:23 | app | occasional | b-x | status label next to an item; the cause, if any, is shown in |
| `browserActionFailed` | Browser step failed | app/src/tools/builtin.ts:548 | app/src/tools/builtin.ts:548 | model | occasional | c |  |
| `commandFailed` | Failed | app/src/tools/commands.ts:178 | app/src/tools/commands.ts:178 | model | occasional | c |  |
| `commandTimedOut` | Timed out | app/src/tools/commands.ts:209 | app/src/tools/commands.ts:209 | model | occasional | c |  |
| `createFileFailed` | Could not create | app/src/tools/builtin.ts:1174 | app/src/tools/builtin.ts:1174 | model | occasional | c |  |
| `endedFailed` | failed | app/src/tools/tasks.ts:80 | app/src/tools/tasks.ts:80 | model | occasional | c |  |
| `endedFailedCode` | failed with exit code {code} | app/src/tools/tasks.ts:79 | app/src/tools/tasks.ts:79 | model | occasional | c |  |
| `fileCutOff` | Ran out of room writing | app/src/agent/agentLoop.ts:2244 | app/src/agent/agentLoop.ts:2244 | model | occasional | c |  |
| `literal:agentLoop#sandbox-vm` | The sandbox VM is not available on this computer. | app/src/agent/agentLoop.ts:1229 | app/src/agent/agentLoop.ts:1216 | model | occasional | c |  |
| `literal:memoryTool#action` | Use action add with text, or replace and remove with an id. | app/src/tools/memory.ts:34 | app/src/tools/memory.ts:96 | model | occasional | c |  |
| `literal:permissions#blocked` | The user has blocked this in the Permissions settings. Do not try it another way. | app/src/agent/permissions.ts:285 | app/src/agent/permissions.ts:441 | model | occasional | c |  |
| `literal:widget#not-running` | That server is not running. | app/src/chat/widget.ts:61 | unknown | model | occasional | c |  |
| `tool:browser#error` | {passthrough: browser result.error.message + hint} | app/src/tools/builtin.ts:13 | app/src/tools/builtin.ts:13 | model | occasional | c |  |
| `tool:create_file#error` | {passthrough: create_file result.error} | app/src/tools/builtin.ts:1180 | app/src/tools/builtin.ts:1180 | model | occasional | c |  |
| `tool:generate_image#error` | {passthrough: image job result.error or result.code} | app/src/tools/image.ts:157 | app/src/tools/image.ts:157 | model | occasional | c |  |
| `tool:git#error` | {passthrough: git IPC result.error (diff/log/branches/commit/checkout)} | app/src/tools/git.ts:164 | app/src/tools/git.ts:164 | model | occasional | c |  |
| `tool:git-status#error` | {passthrough: git status error, prefixed 'Git could not read the repository:'} | app/src/tools/git.ts:43 | app/src/tools/git.ts:43 | model | occasional | c |  |
| `tool:hook#message` | {passthrough: PreToolUse hook message (pre.message)} | app/src/agent/agentLoop.ts:1216 | app/src/agent/agentLoop.ts:1216 | model | occasional | c |  |
| `tool:hook-post#message` | {passthrough: PostToolUse hook message (post.message)} | app/src/agent/agentLoop.ts:1259 | app/src/agent/agentLoop.ts:1259 | model | occasional | c |  |
| `tool:mcp#error` | {passthrough: MCP tool result.error} | app/src/tools/mcp.ts:163 | app/src/tools/mcp.ts:163 | model | occasional | c |  |
| `tool:read_file#error` | {passthrough: files read result.error (also edit/write :186, :252)} | app/src/tools/files.ts:101 | app/src/tools/files.ts:101 | model | occasional | c |  |
| `tool:read_url#reason` | {passthrough: page.reason from read_url IPC} | app/src/tools/builtin.ts:250 | app/src/tools/builtin.ts:250 | model | occasional | c |  |
| `tool:research-note#error` | {passthrough: autoMemory cleaned.error line text (see literal autoMemory#line-error)} | app/src/project/autoMemory.ts:118 | app/src/tools/memory.ts:96 | model | occasional | c |  |
| `tool:run_command#result` | {passthrough: window.draggy command result.error} | app/src/tools/commands.ts:178 | app/src/tools/commands.ts:181 | model | occasional | c |  |
| `tool:save_memory#error` | {passthrough: parsed.error / next.error from memory edit (see literal memoryTool#action)} | app/src/tools/memory.ts:96 | app/src/tools/memory.ts:96 | model | occasional | c |  |
| `tool:search_library#error` | {passthrough: library search result.error} | app/src/tools/builtin.ts:1255 | app/src/tools/builtin.ts:1255 | model | occasional | c |  |
| `tool:search_web#reason` | {passthrough: search reason from search IPC} | app/src/tools/builtin.ts:197 | app/src/tools/builtin.ts:197 | model | occasional | c |  |
| `tool:use_skill#error` | {passthrough: skills IPC result.error or thrown text} | app/src/tools/skills.ts:66 | app/src/tools/skills.ts:66 | model | occasional | c |  |
| `tool:video_view#error` | {passthrough: video selection/reply error (also :301, :364)} | app/src/tools/video.ts:285 | app/src/tools/video.ts:285 | model | occasional | c |  |
| `toolCallFailed` | Failed to call | app/src/tools/mcp.ts:160 | app/src/tools/mcp.ts:160 | model | occasional | c |  |
| `toolRefused` | Refused | app/src/agent/agentLoop.ts:1278 | app/src/agent/agentLoop.ts:1278 | model | occasional | c |  |
| `display:ErrorBoundary.tsx#error-message` | {passthrough: React render error (Error.message)} | app/src/ErrorBoundary.tsx:58 | app/src/ErrorBoundary.tsx:58 | app | internal | d | should not happen; the generic entry covers it if it does |
| `errorFallback` | An unexpected error occurred. | app/src/ErrorBoundary.tsx:58 | app/src/ErrorBoundary.tsx:58 | app | internal | d | should not happen; the generic entry covers it if it does |
| `errorTitle` | Something went wrong | app/src/ErrorBoundary.tsx:55 | app/src/ErrorBoundary.tsx:55 | app | internal | d | should not happen; the generic entry covers it if it does |
| `literal:cloudVoice#desktop-only` | Cloud voices need the desktop app. | app/src/voice/cloudVoice.ts:34 | unknown | app | internal | d | should not happen; the generic entry covers it if it does |
| `literal:imageJob#no-engine` | The image engine is not available in this build. | app/src/images/imageJob.ts:10 | app/src/chat/ImageCard.tsx:137 | app | internal | d | should not happen; the generic entry covers it if it does |
| `literal:llama#desktop-only` | Downloading a model requires the desktop app. | app/src/llama.ts:713 | app/src/settings/useModelManager.ts:259 | app | internal | d | should not happen; the generic entry covers it if it does |

### App shell (Tauri)

| Key | English text or pattern | Raised at | Shown at | Sees it | Freq | Group | Entry |
|---|---|---|---|---|---|---|---|
| `helper:ipc/providers/account.rs::install` | Claude Code is not installed. | app/src-tauri/src/ipc/providers/account.rs:306 | unknown | unknown | common | a' | account-runtime-unavailable |
| `helper:ipc/providers/account.rs::list_models` | Claude Code did not answer in time. | app/src-tauri/src/ipc/providers/account.rs:550 | unknown | unknown | common | a' | account-runtime-unavailable |
| `helper:ipc/providers/account.rs::new` | The account folder is not valid. | app/src-tauri/src/ipc/providers/account.rs:448 | unknown | unknown | common | a' | account-runtime-unavailable |
| `helper:ipc/providers/account.rs::new` | The account folder could not be made. | app/src-tauri/src/ipc/providers/account.rs:451 | unknown | unknown | occasional | a' | account-runtime-unavailable |
| `helper:ipc/providers/account.rs::new` | The work folder could not be made. | app/src-tauri/src/ipc/providers/account.rs:452 | unknown | unknown | occasional | a' | account-runtime-unavailable |
| `helper:ipc/providers/account/claude_chat.rs::control` | {passthrough: error} | app/src-tauri/src/ipc/providers/account/claude_chat.rs:442 | unknown | unknown | occasional | a' | account-runtime-unavailable |
| `helper:ipc/providers/account/codex.rs::events` | Codex stopped. | app/src-tauri/src/ipc/providers/account/codex.rs:451 | unknown | unknown | occasional | a' | account-runtime-unavailable |
| `helper:ipc/providers/account/codex.rs::models` | Codex did not answer in time. | app/src-tauri/src/ipc/providers/account/codex.rs:58 | unknown | unknown | common | a' | account-runtime-unavailable |
| `helper:ipc/providers/account/codex.rs::setup` | The account folder is not valid. | app/src-tauri/src/ipc/providers/account/codex.rs:355 | unknown | unknown | common | a' | account-runtime-unavailable |
| `helper:ipc/providers/account/codex.rs::setup` | The account folder could not be made. | app/src-tauri/src/ipc/providers/account/codex.rs:357 | unknown | unknown | occasional | a' | account-runtime-unavailable |
| `helper:ipc/providers/account/codex.rs::setup` | The account folder could not be written. | app/src-tauri/src/ipc/providers/account/codex.rs:360 | unknown | unknown | occasional | a' | account-runtime-unavailable |
| `helper:ipc/providers/account/session.rs::refuse` | {subtype} is not available in Draggy | app/src-tauri/src/ipc/providers/account/session.rs:102 | unknown | unknown | common | a' | account-runtime-unavailable |
| `helper:ipc/providers/account.rs::open_sign_in` | Could not open the browser. | app/src-tauri/src/ipc/providers/account.rs:404 | unknown | unknown | occasional | a' | account-signed-out |
| `helper:ipc/providers/account.rs::sign_in` | {passthrough: message} | app/src-tauri/src/ipc/providers/account.rs:104 | unknown | unknown | occasional | a' | account-signed-out |
| `ipc:providers:account-submit-code` | {passthrough: message} | app/src-tauri/src/ipc/providers/account.rs:620 | app/src/platform/draggyApi.ts:466 | unknown | occasional | a' | account-signed-out |
| `sign-in:refused-or-login` | {passthrough: message} | app/src-tauri/src/ipc/providers/account.rs:104 | unknown | app | occasional | a' | account-signed-out |
| `ipc:gguf:start` | llama-server binary not found | app/src-tauri/src/ipc/gguf.rs:287 | app/src/platform/draggyApi.ts:410 | unknown | common | a' | engine-would-not-start |
| `ipc:api-server:configure` | {passthrough: error.to_string()} | app/src-tauri/src/chat_gateway.rs:91 | app/src/platform/draggyApi.ts:201 | unknown | occasional | a' | port-in-use |
| `ipc:providers:models` | The listing stopped. | app/src-tauri/src/ipc/providers.rs:179 | app/src/platform/draggyApi.ts:462 | unknown | occasional | a' | provider-unknown-error |
| `ipc:providers:models+providers:test` | {passthrough: failure} | app/src-tauri/src/ipc/providers.rs:482 | app/src/platform/draggyApi.ts:462 | unknown | occasional | a' | provider-unknown-error |
| `ipc:providers:models+providers:test` | {passthrough: message} | app/src-tauri/src/ipc/providers.rs:486 | app/src/platform/draggyApi.ts:462 | unknown | occasional | a' | provider-unknown-error |
| `tts:speak#failed` | failed | app/src-tauri/src/ipc/tts.rs:243 | app/src/platform/draggyApi.ts:445 | app | occasional | a' | provider-unknown-error |
| `tts:speak#http-{status}` | http-{status} | app/src-tauri/src/ipc/tts.rs:244 | app/src/platform/draggyApi.ts:445 | app | occasional | a' | provider-unknown-error |
| `helper:browser/adblock.rs::fetch_lists` | a filter list could not be fetched | app/src-tauri/src/browser/adblock.rs:149 | unknown | unknown | occasional | b | download-failed |
| `helper:browser/adblock.rs::fetch_lists` | a filter list could not be read | app/src-tauri/src/browser/adblock.rs:153 | unknown | unknown | occasional | b | download-failed |
| `ipc:gguf:download` | {passthrough: error value} | app/src-tauri/src/ipc/gguf.rs:438 | app/src/platform/draggyApi.ts:414 | unknown | occasional | b | download-failed |
| `ipc:gguf:download` | {passthrough: error.to_string()} | app/src-tauri/src/ipc/gguf.rs:439 | app/src/platform/draggyApi.ts:414 | unknown | occasional | b | download-failed |
| `ipc:colibri:install+colibri:start` | The colibri engine is only available on Windows for now. | app/src-tauri/src/ipc/colibri.rs:28 | app/src/platform/draggyApi.ts:63 | unknown | occasional | b | engine-install-failed |
| `ipc:colibri:install+colibri:start` | {passthrough: error} | app/src-tauri/src/ipc/colibri.rs:56 | app/src/platform/draggyApi.ts:63 | unknown | occasional | b | engine-install-failed |
| `ipc:colibri:start` | {passthrough: error value} | app/src-tauri/src/ipc/colibri.rs:111 | app/src/platform/draggyApi.ts:66 | unknown | occasional | b | engine-install-failed |
| `ipc:colibri:start` | {passthrough: installed["error"]} | app/src-tauri/src/ipc/colibri.rs:112 | app/src/platform/draggyApi.ts:66 | unknown | occasional | b | engine-install-failed |
| `ipc:colibri:start` | colibri is not installed | app/src-tauri/src/ipc/colibri.rs:120 | app/src/platform/draggyApi.ts:66 | unknown | common | b | engine-install-failed |
| `ipc:gguf:setup-engine` | {passthrough: error} | app/src-tauri/src/ipc/gguf.rs:238 | app/src/platform/draggyApi.ts:409 | unknown | occasional | b | engine-install-failed |
| `ipc:video:import` | E_VIDEO_TOO_LARGE | app/src-tauri/src/ipc/video.rs:401 | app/src/platform/draggyApi.ts:148 | unknown | occasional | b | file-too-large |
| `ipc:fs:list` | {passthrough: e.to_string()} | app/src-tauri/src/ipc/files.rs:59 | app/src/platform/draggyApi.ts:178 | unknown | occasional | b | file-unreadable |
| `ipc:fs:list` | {passthrough: error.to_string()} | app/src-tauri/src/ipc/files.rs:268 | app/src/platform/draggyApi.ts:178 | unknown | occasional | b | file-unreadable |
| `ipc:fs:list` | {passthrough: error} | app/src-tauri/src/ipc/files.rs:274 | app/src/platform/draggyApi.ts:178 | unknown | occasional | b | file-unreadable |
| `helper:key_file.rs::read_or_create_secret` | data folder: {x} | app/src-tauri/src/key_file.rs:47 | unknown | unknown | occasional | b | folder-not-writable |
| `helper:key_file.rs::read_or_create_secret` | {FILE} could not be written: {x} | app/src-tauri/src/key_file.rs:61 | unknown | unknown | occasional | b | folder-not-writable |
| `helper:key_file.rs::read_or_create_secret` | {FILE} could not be created: {x} | app/src-tauri/src/key_file.rs:66 | unknown | unknown | occasional | b | folder-not-writable |
| `ipc:run-code` | {passthrough: data folder error} (APPDATA) | app/src-tauri/src/ipc/code_runner.rs:154 | app/src/platform/draggyApi.ts:335 | unknown | occasional | b | folder-not-writable |
| `helper:ipc/git/ops.rs::commit` | A commit needs a message. | app/src-tauri/src/ipc/git/ops.rs:674 | unknown | unknown | common | b | git-command-failed |
| `helper:ipc/git/ops.rs::commit` | The commit message is too long. | app/src-tauri/src/ipc/git/ops.rs:677 | unknown | unknown | common | b | git-command-failed |
| `helper:ipc/git/ops.rs::diff` | This folder is not a git repository. | app/src-tauri/src/ipc/git/ops.rs:262 | unknown | unknown | common | b | git-command-failed |
| `helper:ipc/git/ops.rs::fail` | {passthrough: error.into()} | app/src-tauri/src/ipc/git/ops.rs:52 | unknown | unknown | occasional | b | git-command-failed |
| `helper:ipc/git/ops.rs::show` | That is not a commit. | app/src-tauri/src/ipc/git/ops.rs:501 | unknown | unknown | common | b | git-command-failed |
| `helper:ipc/git/ops.rs::status` | This repository's configuration could run programs, so Draggy will not read it. | app/src-tauri/src/ipc/git/ops.rs:169 | unknown | unknown | occasional | b | git-command-failed |
| `helper:ipc/git/ops.rs::status` | {passthrough: first_line(&result.stderr)} | app/src-tauri/src/ipc/git/ops.rs:200 | unknown | unknown | occasional | b | git-command-failed |
| `ipc:git:diff+git:stage+git:unstage` | That path is outside the project. | app/src-tauri/src/ipc/git.rs:207 | app/src/platform/draggyApi.ts:234 | unknown | common | b | git-command-failed |
| `helper:key_file.rs::machine_id` | ioreg could not run: {x} | app/src-tauri/src/key_file.rs:76 | unknown | unknown | occasional | b | keystore-unavailable |
| `helper:key_file.rs::machine_id` | Saving keys is not available on this system yet | app/src-tauri/src/key_file.rs:93 | unknown | unknown | common | b | keystore-unavailable |
| `helper:key_file.rs::read_or_create_secret` | {FILE} could not be read: {x} | app/src-tauri/src/key_file.rs:45 | unknown | unknown | occasional | b | keystore-unavailable |
| `helper:secrets/local_state.rs::encrypted_key` | {passthrough: error.to_string()} | app/src-tauri/src/secrets/local_state.rs:64 | unknown | unknown | occasional | b | keystore-unavailable |
| `helper:secrets/local_state.rs::load_or_create` | {passthrough: error.to_string()} | app/src-tauri/src/secrets/local_state.rs:28 | unknown | unknown | occasional | b | keystore-unavailable |
| `helper:secrets/local_state.rs::unwrap_key` | {passthrough: error.to_string()} | app/src-tauri/src/secrets/local_state.rs:75 | unknown | unknown | occasional | b | keystore-unavailable |
| `helper:secrets/local_state.rs::write_root` | {passthrough: error.to_string()} | app/src-tauri/src/secrets/local_state.rs:91 | unknown | unknown | occasional | b | keystore-unavailable |
| `helper:ipc/library/scan.rs::read_text` | {passthrough: error.to_string()} | app/src-tauri/src/ipc/library/scan.rs:163 | unknown | unknown | occasional | b | library-indexing-failed |
| `ipc:library:search` | {passthrough: error} | app/src-tauri/src/ipc/library.rs:477 | app/src/platform/draggyApi.ts:272 | unknown | occasional | b | library-indexing-failed |
| `helper:mcp/mod.rs::open` | {passthrough: error.to_string()} | app/src-tauri/src/mcp/mod.rs:305 | unknown | unknown | occasional | b | mcp-server-failed |
| `helper:mcp/mod.rs::search` | {passthrough: found.error} | app/src-tauri/src/mcp/mod.rs:229 | unknown | unknown | occasional | b | mcp-server-failed |
| `ipc:mcp:save` | {passthrough: error} | app/src-tauri/src/ipc/mcp.rs:138 | app/src/platform/draggyApi.ts:386 | unknown | occasional | b | mcp-server-failed |
| `helper:mcp/redirect.rs::callback` | Sign-in was not started. | app/src-tauri/src/mcp/redirect.rs:51 | unknown | unknown | common | b | mcp-sign-in-failed |
| `helper:mcp/redirect.rs::callback` | Sign-in was refused. | app/src-tauri/src/mcp/redirect.rs:54 | unknown | unknown | common | b | mcp-sign-in-failed |
| `helper:mcp/redirect.rs::callback` | Sign-in was not finished in time. | app/src-tauri/src/mcp/redirect.rs:55 | unknown | unknown | occasional | b | mcp-sign-in-failed |
| `helper:mcp/redirect.rs::listen` | {passthrough: error.to_string()} | app/src-tauri/src/mcp/redirect.rs:31 | unknown | unknown | occasional | b | mcp-sign-in-failed |
| `ipc:mcp:sign-in` | That server is not a remote one. | app/src-tauri/src/ipc/mcp.rs:243 | app/src/platform/draggyApi.ts:395 | unknown | common | b | mcp-sign-in-failed |
| `ipc:mcp:sign-in` | {passthrough: error} | app/src-tauri/src/ipc/mcp.rs:248 | app/src/platform/draggyApi.ts:395 | unknown | occasional | b | mcp-sign-in-failed |
| `mcp:oauth-refused` | Sign-in was refused. | app/src-tauri/src/mcp/redirect.rs:54 | unknown | app | occasional | b | mcp-sign-in-failed |
| `helper:ipc/web.rs::search_hits` | No search provider answered. | app/src-tauri/src/ipc/web.rs:132 | unknown | unknown | common | b | offline |
| `helper:ipc/web/sources.rs::request` | url refused | app/src-tauri/src/ipc/web/sources.rs:64 | unknown | unknown | common | b | offline |
| `helper:ipc/web/sources.rs::request` | {passthrough: name} | app/src-tauri/src/ipc/web/sources.rs:97 | unknown | unknown | occasional | b | offline |
| `helper:ipc/web/sources.rs::request` | {host} {name} | app/src-tauri/src/ipc/web/sources.rs:99 | unknown | unknown | occasional | b | offline |
| `helper:ipc/web/sources.rs::request` | {host} limited {x} | app/src-tauri/src/ipc/web/sources.rs:108 | unknown | unknown | occasional | b | offline |
| `helper:ipc/web/sources.rs::request` | {host} answered {status} | app/src-tauri/src/ipc/web/sources.rs:111 | unknown | unknown | common | b | offline |
| `helper:ipc/web/sources.rs::search` | {passthrough: error} | app/src-tauri/src/ipc/web/sources.rs:343 | unknown | unknown | occasional | b | offline |
| `helper:ipc/web/sources.rs::with_summary` | {passthrough: error} | app/src-tauri/src/ipc/web/sources.rs:194 | unknown | unknown | occasional | b | offline |
| `ipc:colibri:install+colibri:start` | The network is not available | app/src-tauri/src/ipc/colibri.rs:34 | app/src/platform/draggyApi.ts:63 | unknown | common | b | offline |
| `ipc:gguf:download` | network unavailable | app/src-tauri/src/ipc/gguf.rs:416 | app/src/platform/draggyApi.ts:414 | unknown | common | b | offline |
| `ipc:gguf:setup-engine` | network unavailable | app/src-tauri/src/ipc/gguf.rs:206 | app/src/platform/draggyApi.ts:409 | unknown | common | b | offline |
| `ipc:read-document` | No readable text found | app/src-tauri/src/ipc/documents.rs:59 | app/src/platform/draggyApi.ts:145 | unknown | occasional | b | pdf-unreadable |
| `ipc:read-document` | {passthrough: error.to_string()} | app/src-tauri/src/ipc/documents.rs:64 | app/src/platform/draggyApi.ts:145 | unknown | occasional | b | pdf-unreadable |
| `helper:terminals/sandbox.rs::default_grant` | {passthrough: spec.to_string()} | app/src-tauri/src/terminals/sandbox.rs:544 | unknown | unknown | occasional | b | sandbox-folder-access |
| `helper:terminals/sandbox.rs::default_grant` | {passthrough: error.to_string()} | app/src-tauri/src/terminals/sandbox.rs:554 | unknown | unknown | occasional | b | sandbox-folder-access |
| `helper:storage/checkpoints.rs::recycle` | {passthrough: error.to_string()} | app/src-tauri/src/storage/checkpoints.rs:169 | unknown | unknown | occasional | b | save-failed |
| `ipc:chat:export-session` | {passthrough: error.to_string()} | app/src-tauri/src/ipc/documents.rs:202 | app/src/platform/draggyApi.ts:484 | unknown | occasional | b | save-failed |
| `ipc:chat:export-session` | That chat is not saved yet. | app/src-tauri/src/ipc/documents.rs:213 | app/src/platform/draggyApi.ts:484 | unknown | common | b | save-failed |
| `ipc:chats:folder` | {passthrough: error.to_string()} | app/src-tauri/src/ipc/storage.rs:358 | app/src/platform/draggyApi.ts:284 | unknown | occasional | b | save-failed |
| `ipc:mcp:forget` | Draggy could not save the MCP settings. | app/src-tauri/src/ipc/mcp.rs:162 | app/src/platform/draggyApi.ts:387 | unknown | occasional | b | save-failed |
| `ipc:mcp:set-enabled` | Draggy could not save the MCP settings. | app/src-tauri/src/ipc/mcp.rs:203 | app/src/platform/draggyApi.ts:393 | unknown | occasional | b | save-failed |
| `helper:legacy_local_storage.rs::read_pairs` | could not list the folder: {e} | app/src-tauri/src/legacy_local_storage.rs:36 | unknown | unknown | occasional | b | startup-failed |
| `helper:legacy_local_storage.rs::read_pairs` | a data file could not be read: {e} | app/src-tauri/src/legacy_local_storage.rs:53 | unknown | unknown | occasional | b | startup-failed |
| `helper:storage/onboarding.rs::decide` | {passthrough: error.to_string()} | app/src-tauri/src/storage/onboarding.rs:59 | unknown | unknown | occasional | b | startup-failed |
| `ipc:onboarding:complete` | Unknown setup path. | app/src-tauri/src/storage/onboarding.rs:108 | app/src/platform/draggyApi.ts:436 | unknown | occasional | b | startup-failed |
| `ipc:onboarding:complete` | {passthrough: error.to_string()} | app/src-tauri/src/storage/onboarding.rs:116 | app/src/platform/draggyApi.ts:436 | unknown | occasional | b | startup-failed |
| `ipc:onboarding:complete+onboarding:reset` | {passthrough: error.to_string()} | app/src-tauri/src/storage/onboarding.rs:37 | app/src/platform/draggyApi.ts:436 | unknown | occasional | b | startup-failed |
| `ipc:telegram:pair-start` | {passthrough: error.to_string()} | app/src-tauri/src/ipc/telegram.rs:325 | app/src/platform/draggyApi.ts:86 | unknown | occasional | b | telegram-pairing-failed |
| `ipc:telegram:pair-start` | Turn Telegram on first. | app/src-tauri/src/ipc/telegram.rs:331 | app/src/platform/draggyApi.ts:86 | unknown | common | b | telegram-pairing-failed |
| `ipc:telegram:pair-start` | Pairing is locked for {secs} more seconds. | app/src-tauri/src/ipc/telegram.rs:336 | app/src/platform/draggyApi.ts:86 | unknown | common | b | telegram-pairing-failed |
| `ipc:telegram:send` | Telegram is off. | app/src-tauri/src/ipc/telegram.rs:364 | app/src/platform/draggyApi.ts:88 | unknown | common | b | telegram-pairing-failed |
| `ipc:telegram:send` | That chat is not paired. | app/src-tauri/src/ipc/telegram.rs:367 | app/src/platform/draggyApi.ts:88 | unknown | common | b | telegram-pairing-failed |
| `ipc:telegram:send+telegram:set-enabled+telegram:set-token` | {passthrough: error.to_string()} | app/src-tauri/src/gateway/telegram.rs:714 | app/src/platform/draggyApi.ts:88 | unknown | occasional | b | telegram-pairing-failed |
| `helper:terminals/commands.rs::refused` | {passthrough: error} | app/src-tauri/src/terminals/commands.rs:89 | unknown | unknown | occasional | b | terminal-unavailable |
| `helper:terminals/pty.rs::new_id` | {passthrough: error.to_string()} | app/src-tauri/src/terminals/pty.rs:155 | unknown | unknown | occasional | b | terminal-unavailable |
| `ipc:commands:run` | {passthrough: error} | app/src-tauri/src/terminals/elevate.rs:99 | app/src/platform/draggyApi.ts:299 | unknown | occasional | b | terminal-unavailable |
| `helper:diagnostics/bundle.rs::save` | {passthrough: error.to_string()} | app/src-tauri/src/diagnostics/bundle.rs:207 | unknown | unknown | occasional | b | unexpected-error |
| `helper:ipc/api_server.rs::list_models` | The models could not be listed. | app/src-tauri/src/ipc/api_server.rs:349 | unknown | unknown | occasional | b | unexpected-error |
| `helper:ipc/mod.rs::run` | {passthrough: error.to_string()} | app/src-tauri/src/ipc/mod.rs:194 | unknown | unknown | occasional | b | unexpected-error |
| `helper:ipc/pdf_writer.rs::on_view` | {passthrough: error.to_string()} | app/src-tauri/src/ipc/pdf_writer.rs:512 | unknown | unknown | occasional | b | unexpected-error |
| `helper:ipc/providers/account.rs::refused` | {passthrough: message} | app/src-tauri/src/ipc/providers/account.rs:615 | unknown | unknown | occasional | b | unexpected-error |
| `helper:ipc/providers/adapters.rs::set` | {passthrough: error.to_string()} | app/src-tauri/src/ipc/providers/adapters.rs:41 | unknown | unknown | occasional | b | unexpected-error |
| `ipc:(shared)#blocking` | {passthrough: error.to_string()} | app/src-tauri/src/ipc/storage.rs:87 | app/src/platform/draggyApi.ts:204 | unknown | occasional | b | unexpected-error |
| `ipc:(shared)#fail` | {passthrough: error.into()} | app/src-tauri/src/ipc/git.rs:138 | app/src/platform/draggyApi.ts:237 | unknown | occasional | b | unexpected-error |
| `ipc:(shared)#failed` | {passthrough: error} | app/src-tauri/src/ipc/video.rs:189 | app/src/platform/draggyApi.ts:157 | unknown | occasional | b | unexpected-error |
| `ipc:(shared)#failure` | {passthrough: error} | app/src-tauri/src/ipc/research.rs:73 | app/src/platform/draggyApi.ts:277 | unknown | occasional | b | unexpected-error |
| `ipc:(shared)#failure` | {passthrough: error.to_string()} | app/src-tauri/src/ipc/library.rs:141 | app/src/platform/draggyApi.ts:204 | unknown | occasional | b | unexpected-error |
| `ipc:(shared)#make_dirs` | {passthrough: error.to_string()} | app/src-tauri/src/terminals/sandbox.rs:219 | app/src/platform/draggyApi.ts:351 | unknown | occasional | b | unexpected-error |
| `ipc:(shared)#open` | {passthrough: error.to_string()} | app/src-tauri/src/ipc/web/keys.rs:126 | app/src/platform/draggyApi.ts:385 | unknown | occasional | b | unexpected-error |
| `ipc:(shared)#outcome` | {passthrough: message} | app/src-tauri/src/ipc/providers.rs:468 | app/src/platform/draggyApi.ts:351 | unknown | occasional | b | unexpected-error |
| `ipc:(shared)#probe` | {passthrough: error.to_string()} | app/src-tauri/src/ipc/hardware.rs:52 | app/src/platform/draggyApi.ts:100 | unknown | occasional | b | unexpected-error |
| `ipc:(shared)#random_name` | {passthrough: error.to_string()} | app/src-tauri/src/terminals/sandbox.rs:224 | app/src/platform/draggyApi.ts:351 | unknown | occasional | b | unexpected-error |
| `ipc:(shared)#refusal` | {passthrough: error.to_string()} | app/src-tauri/src/ipc/video.rs:185 | app/src/platform/draggyApi.ts:154 | unknown | occasional | b | unexpected-error |
| `ipc:(shared)#refused` | {passthrough: error} | app/src-tauri/src/ipc/terminals.rs:200 | app/src/platform/draggyApi.ts:324 | unknown | occasional | b | unexpected-error |
| `ipc:(shared)#refused` | {passthrough: message} | app/src-tauri/src/ipc/storage.rs:52 | app/src/platform/draggyApi.ts:284 | unknown | occasional | b | unexpected-error |
| `ipc:(shared)#status_value` | {passthrough: info.error} | app/src-tauri/src/ipc/telegram.rs:162 | app/src/platform/draggyApi.ts:86 | unknown | occasional | b | unexpected-error |
| `ipc:(shared)#status_value` | {passthrough: error} | app/src-tauri/src/ipc/api_server.rs:254 | app/src/platform/draggyApi.ts:201 | unknown | occasional | b | unexpected-error |
| `ipc:(shared)#video_file` | {passthrough: error.to_string()} | app/src-tauri/src/ipc/video.rs:256 | app/src/platform/draggyApi.ts:154 | unknown | occasional | b | unexpected-error |
| `ipc:(shared)#wrap` | The project folder is not available. | app/src-tauri/src/terminals/sandbox.rs:273 | app/src/platform/draggyApi.ts:351 | unknown | common | b | unexpected-error |
| `ipc:(shared)#wrap` | The command's folder is outside the project. | app/src-tauri/src/terminals/sandbox.rs:280 | app/src/platform/draggyApi.ts:351 | unknown | common | b | unexpected-error |
| `ipc:(shared)#wrap` | {passthrough: spec.to_string()} | app/src-tauri/src/terminals/sandbox.rs:389 | app/src/platform/draggyApi.ts:351 | unknown | occasional | b | unexpected-error |
| `ipc:(shared)#wrap` | {passthrough: error.to_string()} | app/src-tauri/src/terminals/sandbox.rs:418 | app/src/platform/draggyApi.ts:351 | unknown | occasional | b | unexpected-error |
| `ipc:browser-bar-action` | {passthrough: error.to_string()} | app/src-tauri/src/ipc/browser.rs:1715 | app/src/platform/draggyApi.ts:351 | unknown | occasional | b | unexpected-error |
| `ipc:chat:export` | {passthrough: error.to_string()} | app/src-tauri/src/ipc/pdf_writer.rs:450 | app/src/platform/draggyApi.ts:483 | unknown | occasional | b | unexpected-error |
| `ipc:chat:export-session+diagnostics:export` | {passthrough: error.to_string()} | app/src-tauri/src/ipc/logs.rs:263 | app/src/platform/draggyApi.ts:484 | unknown | occasional | b | unexpected-error |
| `ipc:gguf:delete` | {passthrough: error.to_string()} | app/src-tauri/src/ipc/gguf.rs:407 | app/src/platform/draggyApi.ts:413 | unknown | occasional | b | unexpected-error |
| `ipc:gguf:models` | {passthrough: error.to_string()} | app/src-tauri/src/ipc/gguf.rs:394 | app/src/platform/draggyApi.ts:412 | unknown | occasional | b | unexpected-error |
| `ipc:gguf:start` | {passthrough: error value} | app/src-tauri/src/ipc/gguf.rs:104 | app/src/platform/draggyApi.ts:410 | unknown | occasional | b | unexpected-error |
| `ipc:gguf:start` | {passthrough: failure.error} | app/src-tauri/src/ipc/gguf.rs:105 | app/src/platform/draggyApi.ts:410 | unknown | occasional | b | unexpected-error |
| `ipc:notify:done` | {passthrough: error.to_string()} | app/src-tauri/src/ipc/shell.rs:91 | app/src/platform/draggyApi.ts:79 | unknown | occasional | b | unexpected-error |
| `ipc:notify:show` | {passthrough: error.to_string()} | app/src-tauri/src/ipc/shell.rs:104 | app/src/platform/draggyApi.ts:80 | unknown | occasional | b | unexpected-error |
| `ipc:run-code` | {passthrough: error value} | app/src-tauri/src/ipc/code_runner.rs:177 | app/src/platform/draggyApi.ts:335 | unknown | occasional | b | unexpected-error |
| `ipc:run-code` | {passthrough: format!("Unsupported language \"{name} | app/src-tauri/src/ipc/code_runner.rs:178 | app/src/platform/draggyApi.ts:335 | unknown | occasional | b | unexpected-error |
| `ipc:run-code` | {passthrough: error.to_string()} | app/src-tauri/src/ipc/code_runner.rs:207 | app/src/platform/draggyApi.ts:335 | unknown | occasional | b | unexpected-error |
| `ipc:skills:open` | {passthrough: error.to_string()} | app/src-tauri/src/ipc/skills.rs:234 | app/src/platform/draggyApi.ts:249 | unknown | occasional | b | unexpected-error |
| `ipc:skills:read` | {passthrough: error.to_string()} | app/src-tauri/src/ipc/skills.rs:92 | app/src/platform/draggyApi.ts:246 | unknown | occasional | b | unexpected-error |
| `ipc:skills:save` | {passthrough: error.to_string()} | app/src-tauri/src/ipc/skills.rs:202 | app/src/platform/draggyApi.ts:248 | unknown | occasional | b | unexpected-error |
| `ipc:skills:save` | {passthrough: error} | app/src-tauri/src/ipc/skills.rs:222 | app/src/platform/draggyApi.ts:248 | unknown | occasional | b | unexpected-error |
| `keystore:remove` | could not remove {owner} | app/src-tauri/src/secrets.rs:112 | unknown | unknown | occasional | b | unexpected-error |
| `keystore:save` | could not save {owner}.{field} | app/src-tauri/src/secrets.rs:103 | unknown | unknown | occasional | b | unexpected-error |
| `keystore:save-owner` | could not save {owner} | app/src-tauri/src/secrets.rs:136 | unknown | unknown | occasional | b | unexpected-error |
| `splash:failed-phase` | Update didn’t finish. Trying again next launch | app/src-tauri/src/splash.rs:241 | app/src/splash/splashView.ts:32 | app | occasional | b | update-failed |
| `updater:check-failed` | Update check failed. | app/src-tauri/src/ipc/updater.rs:22 | app/src/settings/GeneralPages.tsx:188 | app | common | b | update-failed |
| `updater:install-failed` | Update install failed. | app/src-tauri/src/ipc/updater.rs:23 | app/src/settings/GeneralPages.tsx:188 | app | occasional | b | update-failed |
| `ipc:library:index+video:index` | An index run is already in progress. | app/src-tauri/src/ipc/library.rs:244 | app/src/platform/draggyApi.ts:268 | unknown | common | b | video-failed |
| `ipc:library:index+video:index` | embedding model not available | app/src-tauri/src/ipc/library.rs:248 | app/src/platform/draggyApi.ts:268 | unknown | common | b | video-failed |
| `ipc:library:index+video:index` | That folder no longer exists. | app/src-tauri/src/ipc/library.rs:281 | app/src/platform/draggyApi.ts:268 | unknown | common | b | video-failed |
| `ipc:library:index+video:index` | {passthrough: format!("Embedding stopped: {message} | app/src-tauri/src/ipc/library.rs:320 | app/src/platform/draggyApi.ts:268 | unknown | occasional | b | video-failed |
| `ipc:video:cancel` | E_BAD_ARGS | app/src-tauri/src/ipc/video.rs:689 | app/src/platform/draggyApi.ts:157 | unknown | occasional | b | video-failed |
| `ipc:video:frame+video:frames+video:poster` | E_BAD_ARGS | app/src-tauri/src/ipc/video.rs:294 | app/src/platform/draggyApi.ts:154 | unknown | occasional | b | video-failed |
| `ipc:video:import` | E_BAD_ARGS | app/src-tauri/src/ipc/video.rs:376 | app/src/platform/draggyApi.ts:148 | unknown | occasional | b | video-failed |
| `ipc:video:import` | {passthrough: error.to_string()} | app/src-tauri/src/ipc/video.rs:410 | app/src/platform/draggyApi.ts:148 | unknown | occasional | b | video-failed |
| `ipc:video:import-bytes` | E_BAD_ARGS | app/src-tauri/src/ipc/video.rs:422 | app/src/platform/draggyApi.ts:149 | unknown | occasional | b | video-failed |
| `ipc:video:import-bytes` | {passthrough: error.to_string()} | app/src-tauri/src/ipc/video.rs:442 | app/src/platform/draggyApi.ts:149 | unknown | occasional | b | video-failed |
| `ipc:video:index` | E_BAD_ARGS | app/src-tauri/src/ipc/video.rs:484 | app/src/platform/draggyApi.ts:150 | unknown | occasional | b | video-failed |
| `ipc:video:index` | {passthrough: error.to_string()} | app/src-tauri/src/ipc/video.rs:551 | app/src/platform/draggyApi.ts:150 | unknown | occasional | b | video-failed |
| `ipc:video:index+video:index-status` | {passthrough: error} | app/src-tauri/src/ipc/video.rs:61 | app/src/platform/draggyApi.ts:150 | unknown | occasional | b | video-failed |
| `ipc:video:index-status` | E_BAD_ARGS | app/src-tauri/src/ipc/video.rs:565 | app/src/platform/draggyApi.ts:151 | unknown | occasional | b | video-failed |
| `ipc:(shared)#check_with` | That is not a valid web address. Only http:// and https:// pages can be read. | app/src-tauri/src/browser/policy.rs:37 | app/src/platform/draggyApi.ts:351 | unknown | common | b-x | input check or stop notice that names its own fix, for the p |
| `ipc:chat:export` | the print window is not available | app/src-tauri/src/ipc/pdf_writer.rs:471 | app/src/platform/draggyApi.ts:483 | unknown | common | b-x | input check or stop notice that names its own fix, for the p |
| `ipc:chat:export` | Exporting a PDF is not available on Linux yet. | app/src-tauri/src/ipc/pdf_writer.rs:480 | app/src/platform/draggyApi.ts:483 | unknown | common | b-x | input check or stop notice that names its own fix, for the p |
| `ipc:chat:export` | export is too large | app/src-tauri/src/ipc/documents.rs:81 | app/src/platform/draggyApi.ts:483 | unknown | common | b-x | input check or stop notice that names its own fix, for the p |
| `ipc:chat:export` | export is not an SVG document | app/src-tauri/src/ipc/documents.rs:265 | app/src/platform/draggyApi.ts:483 | unknown | common | b-x | input check or stop notice that names its own fix, for the p |
| `ipc:chat:export` | SVG export contains active markup | app/src-tauri/src/ipc/documents.rs:268 | app/src/platform/draggyApi.ts:483 | unknown | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `ipc:chat:export` | not a PNG | app/src-tauri/src/ipc/documents.rs:280 | app/src/platform/draggyApi.ts:483 | unknown | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `ipc:mcp:save` | There is no server called "{id}". | app/src-tauri/src/mcp/config.rs:125 | app/src/platform/draggyApi.ts:386 | unknown | common | b-x | input check or stop notice that names its own fix, for the p |
| `ipc:mcp:save` | A remote server has to be an https address, or a local one. | app/src-tauri/src/mcp/config.rs:128 | app/src/platform/draggyApi.ts:386 | unknown | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `ipc:mcp:save` | That is not a valid npm package name. | app/src-tauri/src/mcp/config.rs:131 | app/src/platform/draggyApi.ts:386 | unknown | common | b-x | input check or stop notice that names its own fix, for the p |
| `ipc:mcp:save` | A server's environment has to be a set of names and values. | app/src-tauri/src/mcp/config.rs:139 | app/src/platform/draggyApi.ts:386 | unknown | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `ipc:mcp:save` | Draggy could not save the secret. | app/src-tauri/src/ipc/mcp.rs:147 | app/src/platform/draggyApi.ts:386 | unknown | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `ipc:mcp:save` | Draggy could not save the MCP settings. | app/src-tauri/src/ipc/mcp.rs:152 | app/src/platform/draggyApi.ts:386 | unknown | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `ipc:run-code` | No source code provided. | app/src-tauri/src/ipc/code_runner.rs:183 | app/src/platform/draggyApi.ts:335 | unknown | common | b-x | input check or stop notice that names its own fix, for the p |
| `ipc:run-code` | Source is too long to run. | app/src-tauri/src/ipc/code_runner.rs:186 | app/src/platform/draggyApi.ts:335 | unknown | common | b-x | input check or stop notice that names its own fix, for the p |
| `ipc:run-code` | Python is not installed on this machine, so Python code cannot be run here. | app/src-tauri/src/ipc/code_runner.rs:193 | app/src/platform/draggyApi.ts:335 | unknown | common | b-x | input check or stop notice that names its own fix, for the p |
| `ipc:skills:save` | The description is empty. | app/src-tauri/src/ipc/skills.rs:182 | app/src/platform/draggyApi.ts:248 | unknown | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `ipc:skills:save` | The skill is larger than 64 KB. | app/src-tauri/src/ipc/skills.rs:189 | app/src/platform/draggyApi.ts:248 | unknown | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `ipc:skills:save` | The description cannot be written in a skill file. | app/src-tauri/src/ipc/skills.rs:194 | app/src/platform/draggyApi.ts:248 | unknown | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `ipc:skills:save` | A skill called {slug} already exists. | app/src-tauri/src/ipc/skills.rs:200 | app/src/platform/draggyApi.ts:248 | unknown | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `ipc:widget:stage` | empty | app/src-tauri/src/ipc/widgets.rs:106 | app/src/platform/draggyApi.ts:403 | unknown | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `ipc:widget:stage` | too large | app/src-tauri/src/ipc/widgets.rs:109 | app/src/platform/draggyApi.ts:403 | unknown | common | b-x | input check or stop notice that names its own fix, for the p |
| `helper:browser/cdp_webview2.rs::on_ui_thread` | {passthrough: error.to_string()} | app/src-tauri/src/browser/cdp_webview2.rs:61 | unknown | unknown | occasional | b-x | internal guard; reaching it is a bug, the generic entry cove |
| `helper:chat_gateway.rs::restrict_csp` | the CSP is not a policy string | app/src-tauri/src/chat_gateway.rs:403 | unknown | unknown | common | b-x | internal guard; reaching it is a bug, the generic entry cove |
| `helper:ipc/mod.rs::emit` | {passthrough: error.to_string()} | app/src-tauri/src/ipc/mod.rs:273 | unknown | unknown | occasional | b-x | internal guard; reaching it is a bug, the generic entry cove |
| `helper:ipc/mod.rs::ipc_invoke` | a popout bar may only call browser-bar channels | app/src-tauri/src/ipc/mod.rs:213 | unknown | unknown | occasional | b-x | internal guard; reaching it is a bug, the generic entry cove |
| `helper:ipc/mod.rs::ipc_invoke` | {passthrough: error.to_string()} | app/src-tauri/src/ipc/mod.rs:217 | unknown | unknown | occasional | b-x | internal guard; reaching it is a bug, the generic entry cove |
| `helper:ipc/mod.rs::ipc_invoke` | the splash may only call splash channels | app/src-tauri/src/ipc/mod.rs:221 | unknown | unknown | occasional | b-x | internal guard; reaching it is a bug, the generic entry cove |
| `helper:ipc/mod.rs::ipc_invoke` | browser channels are only accepted from the main window | app/src-tauri/src/ipc/mod.rs:225 | unknown | unknown | occasional | b-x | internal guard; reaching it is a bug, the generic entry cove |
| `helper:ipc/mod.rs::ipc_send` | ipc_send is only accepted from the main window | app/src-tauri/src/ipc/mod.rs:254 | unknown | unknown | occasional | b-x | internal guard; reaching it is a bug, the generic entry cove |
| `helper:ipc/mod.rs::ipc_stage` | ipc_stage is only accepted from the main window | app/src-tauri/src/ipc/mod.rs:240 | unknown | unknown | occasional | b-x | internal guard; reaching it is a bug, the generic entry cove |
| `helper:ipc/staging.rs::stage` | staged payload too large | app/src-tauri/src/ipc/staging.rs:44 | unknown | unknown | common | b-x | internal guard; reaching it is a bug, the generic entry cove |
| `helper:key_file.rs::read_or_create_secret` | no random source | app/src-tauri/src/key_file.rs:49 | unknown | unknown | occasional | b-x | internal guard; reaching it is a bug, the generic entry cove |
| `helper:storage/checkpoints.rs::action_of` | unknown checkpoint action {other} | app/src-tauri/src/storage/checkpoints.rs:108 | unknown | unknown | occasional | b-x | internal guard; reaching it is a bug, the generic entry cove |
| `ipc:(shared)#bar_state` | {passthrough: error} | app/src-tauri/src/ipc/browser.rs:1951 | app/src/platform/draggyApi.ts:351 | unknown | occasional | b-x | internal guard; reaching it is a bug, the generic entry cove |
| `ipc:(shared)#emit_load_state` | {passthrough: error} | app/src-tauri/src/ipc/browser.rs:1937 | app/src/platform/draggyApi.ts:351 | unknown | occasional | b-x | internal guard; reaching it is a bug, the generic entry cove |
| `ipc:(shared)#storage` | E_STORAGE_CLOSED | app/src-tauri/src/ipc/video.rs:246 | app/src/platform/draggyApi.ts:154 | unknown | occasional | b-x | internal guard; reaching it is a bug, the generic entry cove |
| `ipc:(shared)#to_value` | {passthrough: error.to_string()} | app/src-tauri/src/ipc/mcp.rs:103 | app/src/platform/draggyApi.ts:398 | unknown | occasional | b-x | internal guard; reaching it is a bug, the generic entry cove |
| `ipc:(shared)#pricing` | {passthrough: error.to_string()} | app/src-tauri/src/ipc/pricing.rs:37 | app/src/platform/draggyApi.ts:224 | unknown | occasional | b-x | prices keep the last good list and say so; nothing to fix |
| `ipc:pricing:configure+pricing:refresh` | {passthrough: error} | app/src-tauri/src/pricing/refresh.rs:183 | app/src/platform/draggyApi.ts:224 | unknown | occasional | b-x | prices keep the last good list and say so; nothing to fix |
| `ipc:pricing:configure+pricing:refresh` | the downloaded list is incomplete | app/src-tauri/src/pricing/refresh.rs:195 | app/src/platform/draggyApi.ts:224 | unknown | occasional | b-x | prices keep the last good list and say so; nothing to fix |
| `ipc:pricing:configure+pricing:refresh` | {passthrough: e.to_string()} | app/src-tauri/src/pricing/refresh.rs:197 | app/src/platform/draggyApi.ts:224 | unknown | occasional | b-x | prices keep the last good list and say so; nothing to fix |
| `ipc:pricing:configure+pricing:refresh` | {passthrough: next.to_string()} | app/src-tauri/src/pricing/refresh.rs:202 | app/src/platform/draggyApi.ts:224 | unknown | occasional | b-x | prices keep the last good list and say so; nothing to fix |
| `ipc:pricing:configure+pricing:refresh` | the rates answer is not usable | app/src-tauri/src/pricing/refresh.rs:225 | app/src/platform/draggyApi.ts:224 | unknown | occasional | b-x | prices keep the last good list and say so; nothing to fix |
| `ipc:pricing:configure+pricing:refresh` | address is not on the pricing allowlist | app/src-tauri/src/pricing/refresh.rs:241 | app/src/platform/draggyApi.ts:224 | unknown | common | b-x | prices keep the last good list and say so; nothing to fix |
| `ipc:pricing:configure+pricing:refresh` | The operation was aborted due to timeout | app/src-tauri/src/pricing/refresh.rs:258 | app/src/platform/draggyApi.ts:224 | unknown | occasional | b-x | prices keep the last good list and say so; nothing to fix |
| `ipc:pricing:configure+pricing:refresh` | answer is too large | app/src-tauri/src/pricing/refresh.rs:264 | app/src/platform/draggyApi.ts:224 | unknown | common | b-x | prices keep the last good list and say so; nothing to fix |
| `ipc:pricing:configure+pricing:refresh` | fetch failed | app/src-tauri/src/pricing/refresh.rs:354 | app/src/platform/draggyApi.ts:224 | unknown | common | b-x | prices keep the last good list and say so; nothing to fix |
| `ipc:pricing:configure+pricing:refresh` | answered {status} | app/src-tauri/src/pricing/refresh.rs:355 | app/src/platform/draggyApi.ts:224 | unknown | common | b-x | prices keep the last good list and say so; nothing to fix |
| `ipc:pricing:configure+pricing:refresh` | {passthrough: error.to_string()} | app/src-tauri/src/ipc/providers/account/install.rs:50 | app/src/platform/draggyApi.ts:224 | unknown | occasional | b-x | prices keep the last good list and say so; nothing to fix |
| `browser:click_blocked` | Another element would receive the click. | app/src-tauri/src/browser/pages.rs:113 | app/src/tools/builtin.ts:12 | model | occasional | c |  |
| `browser:dialog_open` | A dialog is open on the page and is waiting for an answer. | app/src-tauri/src/browser/pages.rs:158 | app/src/tools/builtin.ts:12 | model | occasional | c |  |
| `browser:element_not_found` | The element is not on the page. | app/src-tauri/src/browser/pages.rs:123 | app/src/tools/builtin.ts:12 | model | occasional | c |  |
| `browser:halted` | The user pressed Esc to stop the browser. | app/src-tauri/src/browser/pages.rs:168 | app/src/tools/builtin.ts:12 | model | occasional | c |  |
| `browser:human_verification` | The page is behind a human-verification check and cannot be read automatically. | app/src-tauri/src/browser/pages.rs:63 | app/src/tools/builtin.ts:12 | model | occasional | c |  |
| `browser:invalid_index` | The element number is not one the page has. | app/src-tauri/src/browser/pages.rs:98 | app/src/tools/builtin.ts:12 | model | occasional | c |  |
| `browser:invalid_input` | That input is not one the browser tools accept. | app/src-tauri/src/browser/pages.rs:78 | app/src/tools/builtin.ts:12 | model | occasional | c |  |
| `browser:invalid_key` | That key is not one the browser knows. | app/src-tauri/src/browser/pages.rs:103 | app/src/tools/builtin.ts:12 | model | occasional | c |  |
| `browser:invalid_tab` | There is no tab with that number, or it is the last one. | app/src-tauri/src/browser/pages.rs:88 | app/src/tools/builtin.ts:12 | model | occasional | c |  |
| `browser:navigation_failed` | The page did not load. | app/src-tauri/src/browser/pages.rs:68 | app/src/tools/builtin.ts:12 | model | occasional | c |  |
| `browser:needs_confirmation` | That action pays, deletes, sends or posts, so the user has to confirm it. | app/src-tauri/src/browser/pages.rs:108 | app/src/tools/builtin.ts:12 | model | occasional | c |  |
| `browser:needs_user` | That field needs the user's own input. | app/src-tauri/src/browser/pages.rs:133 | app/src/tools/builtin.ts:12 | model | occasional | c |  |
| `browser:no_dialog` | No dialog is open on the page. | app/src-tauri/src/browser/pages.rs:163 | app/src/tools/builtin.ts:12 | model | occasional | c |  |
| `browser:not_editable` | That element cannot take this action. | app/src-tauri/src/browser/pages.rs:128 | app/src/tools/builtin.ts:12 | model | occasional | c |  |
| `browser:not_navigated` | The browser has not opened a page yet. | app/src-tauri/src/browser/pages.rs:53 | app/src/tools/builtin.ts:12 | model | occasional | c |  |
| `browser:pane_unavailable` | The browser pane could not be shown. | app/src-tauri/src/browser/pages.rs:93 | app/src/tools/builtin.ts:12 | model | occasional | c |  |
| `browser:rate_limited` | The browser has taken too many actions in a minute. | app/src-tauri/src/browser/pages.rs:138 | app/src/tools/builtin.ts:12 | model | occasional | c |  |
| `browser:refused_url` | That address is outside what the browser tools may open. | app/src-tauri/src/browser/pages.rs:58 | app/src/tools/builtin.ts:12 | model | occasional | c |  |
| `browser:screenshot_failed` | The page would not take a screenshot. | app/src-tauri/src/browser/pages.rs:153 | app/src/tools/builtin.ts:12 | model | occasional | c |  |
| `browser:script_failed` | The page did not answer. | app/src-tauri/src/browser/pages.rs:73 | app/src/tools/builtin.ts:12 | model | occasional | c |  |
| `browser:site_denied` | The agent may not act on this site yet. | app/src-tauri/src/browser/pages.rs:143 | app/src/tools/builtin.ts:12 | model | occasional | c |  |
| `browser:stale_ref` | That ref is not on the page any more. | app/src-tauri/src/browser/pages.rs:118 | app/src/tools/builtin.ts:12 | model | occasional | c |  |
| `browser:tab_limit` | Eight tabs are open, which is the most the browser keeps. | app/src-tauri/src/browser/pages.rs:83 | app/src/tools/builtin.ts:12 | model | occasional | c |  |
| `browser:unknown` | The browser step failed. | app/src-tauri/src/browser/pages.rs:178 | app/src/tools/builtin.ts:12 | model | occasional | c |  |
| `browser:user_took_over` | The user took over the browser, so this step was stopped. | app/src-tauri/src/browser/pages.rs:173 | app/src/tools/builtin.ts:12 | model | occasional | c |  |
| `browser:wait_timeout` | The page did not get there in time. | app/src-tauri/src/browser/pages.rs:148 | app/src/tools/builtin.ts:12 | model | occasional | c |  |
| `cdp:page-did-not-answer` | the page did not answer | app/src-tauri/src/browser/cdp_webview2.rs:104 | app/src/tools/builtin.ts:12 | model | occasional | c |  |
| `cdp:page-did-not-answer-in-time` | the page did not answer in time | app/src-tauri/src/browser/cdp_webview2.rs:105 | app/src/tools/builtin.ts:12 | model | occasional | c |  |
| `cdp:protocol-error` | {passthrough: CDP error message from the page or browser} | app/src-tauri/src/browser/cdp.rs:53 | app/src/tools/builtin.ts:12 | model | occasional | c |  |
| `cdp:script-threw` | {passthrough: exception text from page script} (default "the page script threw") | app/src-tauri/src/browser/pages.rs:231 | app/src/tools/builtin.ts:12 | model | occasional | c |  |
| `helper:terminals/tasks.rs (task exit error)` | {passthrough: self.error} | app/src-tauri/src/terminals/tasks.rs:214 | app/src/platform/draggyApi.ts:496 | model | occasional | c |  |
| `helper:terminals/tasks.rs::start` | No command was given. | app/src-tauri/src/terminals/tasks.rs:503 | unknown | model | common | c |  |
| `helper:terminals/tasks.rs::start` | That command is too long to run. | app/src-tauri/src/terminals/tasks.rs:506 | unknown | model | common | c |  |
| `helper:terminals/tasks.rs::start` | The project folder is not available. | app/src-tauri/src/terminals/tasks.rs:509 | unknown | model | common | c |  |
| `helper:terminals/tasks.rs::stop` | There is no task {id} in this chat. Use task_list to see them. | app/src-tauri/src/terminals/tasks.rs:910 | unknown | model | occasional | c |  |
| `helper:terminals/tasks.rs::wait` | That pattern is not a valid regular expression. | app/src-tauri/src/terminals/tasks.rs:853 | unknown | model | internal | c |  |
| `helper:terminals/tasks.rs::write` | Task {x} has already ended. | app/src-tauri/src/terminals/tasks.rs:939 | unknown | model | occasional | c |  |
| `helper:terminals/tasks.rs::write` | Task {x} cannot take input: it was not started on a terminal. | app/src-tauri/src/terminals/tasks.rs:942 | unknown | model | common | c |  |
| `helper:terminals/tasks.rs::write` | {WRITE_FAILED}the terminal is not open | app/src-tauri/src/terminals/tasks.rs:950 | unknown | model | internal | c |  |
| `helper:terminals/vm.rs::install` | {passthrough: error} | app/src-tauri/src/terminals/vm.rs:73 | unknown | model | occasional | c |  |
| `helper:terminals/vm.rs::run` | The sandbox VM is not set up on this computer, so the command was not run. Ask with request_outside_sandbox to run it with the user's approv | app/src-tauri/src/terminals/vm.rs:134 | unknown | model | common | c |  |
| `helper:terminals/vm.rs::run` | {passthrough: error.to_string()} | app/src-tauri/src/terminals/vm.rs:176 | unknown | model | occasional | c |  |
| `ipc:(shared)#prepare` | {passthrough: error.to_string()} | app/src-tauri/src/terminals/vm.rs:127 | app/src/platform/draggyApi.ts:277 | model | occasional | c |  |
| `ipc:get-page-content` | {passthrough: error.to_string()} | app/src-tauri/src/ipc/web.rs:289 | app/src/platform/draggyApi.ts:117 | unknown | occasional | c |  |
| `ipc:video:frames` | E_BAD_ARGS | app/src-tauri/src/ipc/video.rs:648 | app/src/platform/draggyApi.ts:155 | unknown | occasional | c |  |
| `ipc:video:get-index` | E_BAD_ARGS | app/src-tauri/src/ipc/video.rs:589 | app/src/platform/draggyApi.ts:152 | unknown | occasional | c |  |
| `ipc:video:select` | E_BAD_ARGS | app/src-tauri/src/ipc/video.rs:603 | app/src/platform/draggyApi.ts:153 | unknown | occasional | c |  |
| `ipc:video:select` | E_INDEX_NOT_READY | app/src-tauri/src/ipc/video.rs:610 | app/src/platform/draggyApi.ts:153 | model | occasional | c |  |
| `keyerror:modifier` | {name} is not a modifier key. | app/src-tauri/src/browser/keys.rs:72 | app/src/tools/builtin.ts:12 | model | occasional | c |  |
| `keyerror:modifier-2` | {name} is not a modifier key. | app/src-tauri/src/browser/keys.rs:99 | app/src/tools/builtin.ts:12 | model | occasional | c |  |
| `keyerror:no-key` | No key was given. | app/src-tauri/src/browser/keys.rs:84 | app/src/tools/builtin.ts:12 | model | occasional | c |  |
| `keyerror:unknown-key` | {key_part} is not a key Draggy knows. | app/src-tauri/src/browser/keys.rs:128 | app/src/tools/builtin.ts:12 | model | occasional | c |  |
| `policy:invalid-address` | That is not a valid web address. Only http:// and https:// pages can be read. | app/src-tauri/src/browser/policy.rs:50 | app/src/tools/builtin.ts:12 | model | occasional | c |  |
| `policy:protocol-refused` | Refused: that address scheme cannot be opened. Only http:// and https:// pages can be read, so local files and app-internal addresses are ou | app/src-tauri/src/browser/policy.rs:51 | app/src/tools/builtin.ts:12 | model | occasional | c |  |
| `pty:spawn-error` | {passthrough: OS spawn error} | app/src-tauri/src/terminals/pty.rs:143 | app/src-tauri/src/terminals/tasks.rs:592 | model | occasional | c |  |
| `pty:too-many-sessions` | At most 8 terminals can be open at once. | app/src-tauri/src/terminals/pty.rs:175 | app/src-tauri/src/terminals/tasks.rs:592 | model | common | c |  |
| `cdp:bad-protocol-reply` | bad protocol reply: {error} | app/src-tauri/src/browser/cdp_webview2.rs:68 | log-only | log | internal | d | log only, never shown |
| `splash:launch-check-failed` | launch check failed {reason} | app/src-tauri/src/splash.rs:190 | log-only | log | occasional | d | log only, never shown |
| `splash:launch-check-timed-out` | launch check timed out | app/src-tauri/src/splash.rs:191 | log-only | log | occasional | d | log only, never shown |
| `splash:launch-download-failed` | launch download failed {reason} | app/src-tauri/src/splash.rs:226 | log-only | log | occasional | d | log only, never shown |
| `splash:launch-install-failed` | launch install failed {reason} | app/src-tauri/src/splash.rs:234 | log-only | log | occasional | d | log only, never shown |
| `splash:main-window-failed` | main window failed {reason} | app/src-tauri/src/splash.rs:249 | log-only | log | internal | d | log only, never shown |
| `splash:main-window-not-shown` | main window did not show {reason} | app/src-tauri/src/splash.rs:256 | log-only | log | internal | d | log only, never shown |
| `splash:updater-unavailable` | updater unavailable {reason} | app/src-tauri/src/splash.rs:180 | log-only | log | occasional | d | log only, never shown |
| `startup:git-state` | {passthrough: load_git_state error} | app/src-tauri/src/lib.rs:356 | log-only | log | occasional | d | log only, never shown |
| `updater:download-failed` | update download failed {reason} | app/src-tauri/src/ipc/updater.rs:287 | log-only | log | occasional | d | log only, never shown |
| `updater:install-failed-log` | update install failed | app/src-tauri/src/ipc/updater.rs:315 | log-only | log | occasional | d | log only, never shown |
| `updater:silent-check-failed` | silent check failed {reason} | app/src-tauri/src/ipc/updater.rs:198 | log-only | log | occasional | d | log only, never shown |
| `ipc:commands:run+sandbox:gitNotice+sandbox:prepare` | Commands run inside a project, and this conversation has none. | app/src-tauri/src/ipc/commands.rs:41 | app/src/platform/draggyApi.ts:299 | unknown | occasional | d | no caller in the app shows it |
| `ipc:commands:run+sandbox:gitNotice+sandbox:prepare` | That chat has no folder. | app/src-tauri/src/ipc/commands.rs:253 | app/src/platform/draggyApi.ts:299 | unknown | common | d | no caller in the app shows it |
| `ipc:commands:run+sandbox:gitNotice+sandbox:prepare` | The chat folder could not be created. | app/src-tauri/src/ipc/commands.rs:254 | app/src/platform/draggyApi.ts:299 | unknown | occasional | d | no caller in the app shows it |
| `ipc:hardware:benchmark` | cancelled | app/src-tauri/src/ipc/hardware.rs:74 | app/src/platform/draggyApi.ts:101 | unknown | occasional | d | no caller in the app shows it |
| `ipc:hardware:benchmark` | failed | app/src-tauri/src/ipc/hardware.rs:75 | app/src/platform/draggyApi.ts:101 | unknown | occasional | d | no caller in the app shows it |
| `ipc:hardware:benchmark` | {passthrough: error.to_string()} | app/src-tauri/src/ipc/hardware.rs:131 | app/src/platform/draggyApi.ts:101 | unknown | occasional | d | no caller in the app shows it |
| `ipc:hooks:run+shell:open` | {shell} is not installed on this computer. | app/src-tauri/src/terminals/shells.rs:267 | app/src/platform/draggyApi.ts:288 | unknown | common | d | no caller in the app shows it |
| `ipc:hooks:run+shell:open` | cmd is only available on Windows. | app/src-tauri/src/terminals/shells.rs:285 | app/src/platform/draggyApi.ts:288 | unknown | occasional | d | no caller in the app shows it |
| `ipc:import:apply` | too deep | app/src-tauri/src/ipc/import.rs:579 | app/src/platform/draggyApi.ts:253 | unknown | occasional | d | no caller in the app shows it |
| `ipc:import:apply` | {passthrough: error.to_string()} | app/src-tauri/src/ipc/import.rs:581 | app/src/platform/draggyApi.ts:253 | unknown | occasional | d | no caller in the app shows it |
| `ipc:import:apply` | too large | app/src-tauri/src/ipc/import.rs:600 | app/src/platform/draggyApi.ts:253 | unknown | common | d | no caller in the app shows it |
| `ipc:import:apply` | badName | app/src-tauri/src/ipc/import.rs:610 | app/src/platform/draggyApi.ts:253 | unknown | occasional | d | no caller in the app shows it |
| `ipc:import:apply` | exists | app/src-tauri/src/ipc/import.rs:614 | app/src/platform/draggyApi.ts:253 | unknown | occasional | d | no caller in the app shows it |
| `ipc:import:apply` | copyFailed | app/src-tauri/src/ipc/import.rs:619 | app/src/platform/draggyApi.ts:253 | unknown | occasional | d | no caller in the app shows it |
| `ipc:import:apply` | noCommandFolder | app/src-tauri/src/ipc/import.rs:667 | app/src/platform/draggyApi.ts:253 | unknown | occasional | d | no caller in the app shows it |
| `ipc:import:apply` | No home folder. | app/src-tauri/src/ipc/import.rs:740 | app/src/platform/draggyApi.ts:253 | unknown | occasional | d | no caller in the app shows it |
| `ipc:import:apply` | Draggy could not save the MCP settings. | app/src-tauri/src/ipc/import.rs:754 | app/src/platform/draggyApi.ts:253 | unknown | occasional | d | no caller in the app shows it |
| `ipc:shell:open` | The terminal is not available on this computer. | app/src-tauri/src/ipc/terminals.rs:266 | app/src/platform/draggyApi.ts:324 | unknown | common | d | no caller in the app shows it |
| `ipc:shell:open` | {passthrough: error} | app/src-tauri/src/ipc/terminals.rs:274 | app/src/platform/draggyApi.ts:324 | unknown | occasional | d | no caller in the app shows it |
| `ipc:telegram:ask-approval` | Telegram is off. | app/src-tauri/src/ipc/telegram.rs:380 | app/src/platform/draggyApi.ts:89 | unknown | common | d | no caller in the app shows it |
| `ipc:tier:catalog+tier:report` | {passthrough: error.to_string()} | app/src-tauri/src/ipc/tier.rs:67 | app/src/platform/draggyApi.ts:95 | unknown | occasional | d | no caller in the app shows it |
| `ipc:tier:report` | {passthrough: error.to_string()} | app/src-tauri/src/ipc/tier.rs:265 | app/src/platform/draggyApi.ts:97 | unknown | occasional | d | no caller in the app shows it |
| `helper:chat_gateway.rs::refuse` | {passthrough: message} (kind provider-unknown-error) | app/src-tauri/src/chat_gateway.rs:303 | unknown | unknown | occasional | d | no caller in the app shows it, or it is never raised |
| `helper:browser/adblock.rs::fetch_lists` | the HTTP client failed to start | app/src-tauri/src/browser/adblock.rs:140 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `helper:browser/adblock.rs::load` | the filter engine failed to build | app/src-tauri/src/browser/adblock.rs:132 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `helper:browser/cdp_webview2.rs::parse_reply` | bad protocol reply: {error} | app/src-tauri/src/browser/cdp_webview2.rs:68 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `helper:ipc/files.rs::keep` | no blob folder | app/src-tauri/src/ipc/files.rs:140 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `helper:ipc/pdf_writer.rs::on_view` | the print window closed | app/src-tauri/src/ipc/pdf_writer.rs:513 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `helper:ipc/pdf_writer.rs::print` | the print window closed | app/src-tauri/src/ipc/pdf_writer.rs:557 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `helper:ipc/pdf_writer.rs::print` | the print window has no page | app/src-tauri/src/ipc/pdf_writer.rs:586 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `helper:ipc/pdf_writer.rs::print` | the printer returned no document | app/src-tauri/src/ipc/pdf_writer.rs:618 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `helper:ipc/pdf_writer.rs::print` | the printer returned an unreadable document | app/src-tauri/src/ipc/pdf_writer.rs:621 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `helper:ipc/providers/account.rs::login_steps` | Claude Code gave no sign-in page. | app/src-tauri/src/ipc/providers/account.rs:378 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `helper:ipc/providers/account/codex_chat.rs::run` | Codex gave no thread. | app/src-tauri/src/ipc/providers/account/codex_chat.rs:282 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `helper:ipc/providers/adapters.rs::header_map` | invalid header name | app/src-tauri/src/ipc/providers/adapters.rs:169 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `helper:ipc/providers/adapters.rs::header_map` | invalid header value | app/src-tauri/src/ipc/providers/adapters.rs:170 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `helper:ipc/staging.rs::stage` | invalid staged payload | app/src-tauri/src/ipc/staging.rs:28 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `helper:ipc/staging.rs::stage` | too many staged payloads | app/src-tauri/src/ipc/staging.rs:32 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `helper:ipc/staging.rs::take` | unknown staged payload | app/src-tauri/src/ipc/staging.rs:57 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `helper:ipc/staging.rs::take` | incomplete staged payload | app/src-tauri/src/ipc/staging.rs:60 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `helper:ipc/staging.rs::take` | invalid staged arguments | app/src-tauri/src/ipc/staging.rs:64 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `helper:ipc/web/sources.rs::parsed` | unreadable body | app/src-tauri/src/ipc/web/sources.rs:122 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `helper:key_file.rs::machine_id` | this Mac reports no hardware UUID | app/src-tauri/src/key_file.rs:78 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `helper:key_file.rs::machine_id` | this system has no machine id | app/src-tauri/src/key_file.rs:87 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `helper:key_file.rs::read_or_create_secret` | {FILE} is damaged | app/src-tauri/src/key_file.rs:43 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `helper:mcp/mod.rs::getrandom_bytes` | no randomness for the sign-in | app/src-tauri/src/mcp/mod.rs:236 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `helper:mcp/redirect.rs::random_token` | no randomness for the sign-in | app/src-tauri/src/mcp/redirect.rs:167 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `helper:secrets/local_state.rs::encrypted_key` | Local State has a non-string encrypted_key | app/src-tauri/src/secrets/local_state.rs:68 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `helper:secrets/local_state.rs::read_root` | Local State could not be read: {e} | app/src-tauri/src/secrets/local_state.rs:50 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `helper:secrets/local_state.rs::read_root` | Local State is not a JSON object | app/src-tauri/src/secrets/local_state.rs:53 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `helper:secrets/local_state.rs::write_root` | Local State could not be written: {e} | app/src-tauri/src/secrets/local_state.rs:93 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `helper:secrets/local_state.rs::write_root` | Local State could not be replaced: {e} | app/src-tauri/src/secrets/local_state.rs:94 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `helper:secrets/vault.rs::cipher` | the key has the wrong length | app/src-tauri/src/secrets/vault.rs:25 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `helper:secrets/vault.rs::decrypt` | the blob has no v10 prefix | app/src-tauri/src/secrets/vault.rs:58 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `helper:secrets/vault.rs::decrypt` | the blob failed authentication | app/src-tauri/src/secrets/vault.rs:65 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `helper:secrets/vault.rs::encrypt` | no randomness for the nonce | app/src-tauri/src/secrets/vault.rs:42 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `helper:secrets/vault.rs::encrypt` | the encryption failed | app/src-tauri/src/secrets/vault.rs:46 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `helper:terminals/commands.rs::begin` | The command was cancelled. | app/src-tauri/src/terminals/commands.rs:341 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `ipc:(shared)#db` | library is closed | app/src-tauri/src/ipc/library.rs:161 | app/src/platform/draggyApi.ts:204 | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `ipc:chat:export-session` | The chat database is not open. | app/src-tauri/src/ipc/documents.rs:193 | app/src/platform/draggyApi.ts:484 | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `ipc:db:import` | The chat database is not open. | app/src-tauri/src/ipc/storage.rs:278 | app/src/platform/draggyApi.ts:173 | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `ipc:pricing:configure+pricing:refresh` | answer is not JSON | app/src-tauri/src/pricing/refresh.rs:266 | app/src/platform/draggyApi.ts:224 | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `ipc:read-document` | No document data | app/src-tauri/src/ipc/documents.rs:51 | app/src/platform/draggyApi.ts:145 | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `ipc:telegram:ask-approval+telegram:send` | bad chat id | app/src-tauri/src/ipc/telegram.rs:292 | app/src/platform/draggyApi.ts:89 | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `ipc:telegram:unpair` | bad chat id | app/src-tauri/src/ipc/telegram.rs:348 | app/src/platform/draggyApi.ts:87 | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `ipc:unknown-channel` | unknown channel: {channel} | app/src-tauri/src/ipc/mod.rs:76 | app/src/platform/bridge.ts:31 | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `ipc:widget:stage` | no randomness | app/src-tauri/src/ipc/widgets.rs:111 | app/src/platform/draggyApi.ts:403 | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `startup:build-expect` | error while building Draggy | app/src-tauri/src/lib.rs:423 | log-only | terminal | internal | d | should not happen; the generic entry covers it if it does |
| `startup:gateway-bind` | The local chat gateway could not start: {error} | app/src-tauri/src/lib.rs:302 | app/src-tauri/src/lib.rs:253 | app | internal | d | should not happen; the generic entry covers it if it does |
| `startup:gateway-csp` | The local chat gateway could not be set up: {error} | app/src-tauri/src/lib.rs:305 | app/src-tauri/src/lib.rs:253 | app | internal | d | should not happen; the generic entry covers it if it does |
| `updater:disabled-in-dev` | Updates are disabled in development. | app/src-tauri/src/ipc/updater.rs:20 | app/src/settings/GeneralPages.tsx:190 | app | internal | d | should not happen; the generic entry covers it if it does |
| `updater:unavailable` | Update support is unavailable. | app/src-tauri/src/ipc/updater.rs:21 | app/src/settings/GeneralPages.tsx:190 | app | internal | d | should not happen; the generic entry covers it if it does |

### Core libraries

| Key | English text or pattern | Raised at | Shown at | Sees it | Freq | Group | Entry |
|---|---|---|---|---|---|---|---|
| `account-limit-reached` | {provider} has used up the plan's allowance for now. Wait for it to reset, or pick another model. | core/crates/providers/src/claude/adapter.rs:271 | app/src/ai/engineErrors.ts:44 | app | occasional | a | account-limit-reached |
| `account-runtime-unavailable` | {provider} could not be started on this computer. Try again in a moment. | core/crates/providers/src/models.rs:238 | app/src/ai/engineErrors.ts:45 | app | occasional | a | account-runtime-unavailable |
| `account-signed-out` | {provider} is signed out. Sign in again in Settings, under Providers. | core/crates/providers/src/claude/adapter.rs:278 | app/src/ai/engineErrors.ts:43 | app | occasional | a | account-signed-out |
| `provider-context-too-long` | {provider} cannot take a conversation this long for this model. Start a new chat. | core/crates/providers/src/errors.rs:187 | app/src/ai/engineErrors.ts:39 | app | occasional | a | provider-context-too-long |
| `provider-invalid-key` | {provider} did not accept the API key. Check it in Settings, under Providers. | core/crates/providers/src/errors.rs:187 | app/src/ai/engineErrors.ts:35 | app | common | a | provider-invalid-key |
| `provider-model-not-found` | {provider} does not offer this model. Choose another one in the model menu. | core/crates/providers/src/errors.rs:187 | app/src/ai/engineErrors.ts:38 | app | occasional | a | provider-model-not-found |
| `provider-no-credit` | {provider} says the account has no credit or quota left. | core/crates/providers/src/errors.rs:187 | app/src/ai/engineErrors.ts:36 | app | occasional | a | provider-no-credit |
| `provider-rate-limited` | {provider} is limiting requests right now. Wait a moment, then send the message again. | core/crates/providers/src/errors.rs:187 | app/src/ai/engineErrors.ts:37 | app | common | a | provider-rate-limited |
| `provider-refused` | {provider} declined to answer this request. | core/crates/providers/src/errors.rs:187 | app/src/ai/engineErrors.ts:40 | app | occasional | a | provider-refused |
| `provider-region-unavailable` | {provider} is not available in your country or region. | core/crates/providers/src/errors.rs:187 | app/src/ai/engineErrors.ts:41 | app | occasional | a | provider-region-unavailable |
| `provider-unknown-error` | {provider} reported a problem: {text} | core/crates/providers/src/errors.rs:187 | app/src/ai/engineErrors.ts:42 | app | common | a | provider-unknown-error |
| `provider-unreachable` | {provider} could not be reached. Check the connection, or that the server is running. | core/crates/providers/src/errors.rs:68 | app/src/ai/engineErrors.ts:34 | app | common | a | provider-unreachable |
| `RpcError (closed)` | The runtime closed its connection | core/crates/providers/src/rpc.rs:18 | app/src/ai/llamaStream.ts:88 | app | occasional | a' | account-runtime-unavailable |
| `RpcError (remote)` | {passthrough: runtime JSON-RPC error message} | core/crates/providers/src/rpc.rs:425 | app/src/ai/llamaStream.ts:88 | app | occasional | a' | account-runtime-unavailable |
| `RpcError (timeout)` | {method} got no answer in {ms} ms | core/crates/providers/src/rpc.rs:340 | app/src/ai/llamaStream.ts:88 | app | occasional | a' | account-runtime-unavailable |
| `RuntimeUnavailable (build)` | Claude Code has no build for {platform} {arch} | core/crates/providers/src/claude/binary.rs:193 | app-src-tauri/src/ipc/providers/account/claude_chat.rs:119 | app | occasional | a' | account-runtime-unavailable |
| `RuntimeUnavailable (checksum)` | Checksum mismatch for {name} | core/crates/providers/src/claude/binary.rs:219 | app-src-tauri/src/ipc/providers/account/claude_chat.rs:119 | app | occasional | a' | account-runtime-unavailable |
| `RuntimeUnavailable (codex)` | {passthrough: codex install/start failure} | core/crates/providers/src/codex/binary.rs:166 | app-src-tauri/src/ipc/providers/account/codex_chat.rs:245 | app | occasional | a' | account-runtime-unavailable |
| `RuntimeUnavailable (given up)` | The runtime crashed too often and was given up on | core/crates/providers/src/account/supervisor.rs:104 | app-src-tauri/src/ipc/providers/account/claude_chat.rs:119 | app | occasional | a' | account-runtime-unavailable |
| `RuntimeUnavailable (start)` | {passthrough: runtime start failure text} | core/crates/providers/src/account/supervisor.rs:196 | app-src-tauri/src/ipc/providers/account/claude_chat.rs:119 | app | occasional | a' | account-runtime-unavailable |
| `ListError::Failure` | {ProviderError Display} | core/crates/providers/src/models.rs:39 | app-src-tauri/src/ipc/providers.rs:473 | app | occasional | a' | provider-unknown-error |
| `ListError::Other` | {message} | core/crates/providers/src/models.rs:40 | app-src-tauri/src/ipc/providers.rs:486 | app | occasional | a' | provider-unknown-error |
| `provider:listing-failure` | {provider} could not be reached... (same BY_KIND texts) | core/crates/providers/src/models.rs:31 | app/src/providers/ProviderRows.tsx:210 | app | occasional | a' | provider-unknown-error |
| `OfficeError::Build` | could not build the {format} file: {message} | core/crates/documents/src/office_error.rs:34 | unknown | unknown | occasional | b | file-unreadable |
| `OfficeError::Corrupt` | a corrupt part in the package: {0} | core/crates/documents/src/office_error.rs:32 | app/src/chat/useChatSession.ts:449 | app | occasional | b | file-unreadable |
| `OfficeError::NoBody` | No document body found | core/crates/documents/src/office_error.rs:11 | app/src/chat/useChatSession.ts:449 | app | occasional | b | file-unreadable |
| `OfficeError::NoSlides` | No slides found | core/crates/documents/src/office_error.rs:13 | app/src/chat/useChatSession.ts:449 | app | occasional | b | file-unreadable |
| `OfficeError::NotAPackage` | Not a valid Office file | core/crates/documents/src/office_error.rs:9 | app/src/chat/useChatSession.ts:449 | app | occasional | b | file-unreadable |
| `OfficeError::Unsupported` | Unsupported document type | core/crates/documents/src/office_error.rs:7 | app/src/chat/useChatSession.ts:449 | app | occasional | b | file-unreadable |
| `OfficeError::Write` | could not write the file: {0} | core/crates/documents/src/office_error.rs:42 | unknown | unknown | occasional | b | file-unreadable |
| `KeystoreError (set/delete)` | could not save {owner}.{field} | app-src-tauri/src/secrets.rs:103 | app/src/providers/ProviderRows.tsx:169 | app | occasional | b | keystore-unavailable |
| `Method::Pub (HTTP)` | {message} | core/crates/providers/src/http.rs:60 | unknown | unknown | occasional | b | mcp-server-failed |
| `NetError::Failed` | {passthrough: reqwest error without URL} | core/crates/mcp/src/net.rs:63 | app/src/settings/McpPanel.tsx:339 | app | common | b | mcp-server-failed |
| `NetError::Timeout` | request timed out | core/crates/mcp/src/net.rs:61 | app/src/settings/McpPanel.tsx:339 | app | occasional | b | mcp-server-failed |
| `TransportError::Net` | {passthrough: reqwest/network error} | core/crates/mcp/src/http.rs:57 | app/src/settings/McpPanel.tsx:339 | app | common | b | mcp-server-failed |
| `TransportError::Status` | {message} | core/crates/mcp/src/http.rs:58 | app/src/settings/McpPanel.tsx:339 | app | common | b | mcp-server-failed |
| `mcp:server-start-failed` | Failed to start (title); detail = server error text | core/crates/mcp/src/server.rs:1028 | app/src/settings/McpPanel.tsx:98 | app | common | b | mcp-server-failed |
| `mcp:stdio-handshake` | {error.message}: {stderr tail} | core/crates/mcp/src/server.rs:892 | app/src/settings/McpPanel.tsx:339 | app | occasional | b | mcp-server-failed |
| `OauthError::InvalidUrl` | Invalid URL | core/crates/mcp/src/oauth.rs:78 | app/src/extensions/RemoteServers.tsx:67 | app | occasional | b | mcp-sign-in-failed |
| `OauthError::Json` | invalid json | core/crates/mcp/src/oauth.rs:82 | none (result discarded) | unknown | occasional | b | mcp-sign-in-failed |
| `OauthError::Net` | {0} | core/crates/mcp/src/oauth.rs:84 | none (result discarded) | unknown | occasional | b | mcp-sign-in-failed |
| `OauthError::Refused` | The sign-in server answered {status}: {body} | core/crates/mcp/src/oauth.rs:80 | none (result discarded) | unknown | occasional | b | mcp-sign-in-failed |
| `mcp:http-sign-in-hint` | That server wants you to sign in first. | core/crates/mcp/src/server.rs:672 | app/src/settings/McpPanel.tsx:339 | app | occasional | b | mcp-sign-in-failed |
| `mcp:remote-sign-in` | {passthrough: sign-in error from OAuth, IPC returns {success:false,error}} | app-src-tauri/src/ipc/mcp.rs:237 | app/src/extensions/RemoteServers.tsx:118 | unknown | occasional | b | mcp-sign-in-failed |
| `OfficeError::PdfNoText` | This PDF has no text to extract. It is most likely a scan or a set of images, and Draggy does not run OCR. | core/crates/documents/src/office_error.rs:19 | app/src/chat/useChatSession.ts:449 | app | common | b | pdf-unreadable |
| `OfficeError::PdfOpen` | This PDF could not be opened: {0} | core/crates/documents/src/office_error.rs:17 | app/src/chat/useChatSession.ts:449 | app | occasional | b | pdf-unreadable |
| `OfficeError::PdfPassword` | This PDF is password protected, so its text cannot be read. | core/crates/documents/src/office_error.rs:15 | app/src/chat/useChatSession.ts:449 | app | occasional | b | pdf-unreadable |
| `tool:documents` | Unsupported document type \| This PDF is password protected... \| No readable text found | core/crates/documents/src/office_error.rs:7 | app/src/chat/useChatSession.ts:449 | app | common | b | pdf-unreadable |
| `storage:ipc-refused` | {error.to_string()} (success:false) | app-src-tauri/src/ipc/storage.rs:51 | app/src/project/MemoryEditor.tsx:90 | app | occasional | b | save-failed |
| `provider:turn-error-kind` | rate-limit / network / memory / context / engine / budget / unknown (regex on message text) | app/src/agent/turnHistory.ts:186 | app/src/chat/AssistantTurn.tsx:45 | app | common | b | spending-limit-reached |
| `ProviderError (Display)` | {message} (or the kind name when no message) | core/crates/providers/src/types.rs:240 | app/src/ai/engineErrors.ts:118 | app | common | b | unexpected-error |
| `TurnError::Engine` | {0} | core/crates/agent/src/agent_loop.rs:655 | unknown | terminal | occasional | b | unexpected-error |
| `TurnError::Model` | {0} | core/crates/agent/src/agent_loop.rs:658 | unknown | terminal | occasional | b | unexpected-error |
| `provider:failed-turn-render` | {friendly line or raw error} | app/src/agent/taskManager.ts:888 | app/src/chat/AssistantTurn.tsx:131 | app | common | b | unexpected-error |
| `provider:gateway-sse-error` | {\"error\":{\"kind\",\"status\",\"message\",\"provider\",\"resetsAt\"}} | core/crates/providers/src/gateway.rs:224 | app/src/ai/llamaStream.ts:88 | app | common | b | unexpected-error |
| `tool:chat-tool-card` | TOOL RESULT (<tool>): Failed - <msg> | app/src/tools/mcp.ts:157 | app/src/chat/WorkBlock.tsx:507 | app | common | b | unexpected-error |
| `TransportError::Json` | invalid json | core/crates/mcp/src/http.rs:64 | app/src/tools/mcp.ts:163 | model | occasional | c |  |
| `TransportError::NoAnswer` | The server gave no answer to {0}. | core/crates/mcp/src/http.rs:60 | app/src/tools/mcp.ts:163 | model | occasional | c |  |
| `TransportError::Server` | {0} | core/crates/mcp/src/http.rs:62 | app/src/tools/mcp.ts:163 | model | occasional | c |  |
| `mcp:server-stopped` | The {id} server was stopped. | core/crates/mcp/src/server.rs:414 | app/src/tools/mcp.ts:153 | model | occasional | c |  |
| `mcp:tool-call-failed` | TOOL RESULT (<tool>): Failed - {error} | core/crates/mcp/src/server.rs:346 | app/src/tools/mcp.ts:163 | model | common | c |  |
| `tool:files` | could not change the file: {0}; Nothing was given to replace.; That is a folder, not a file. | core/crates/tools/src/files.rs:99 | app/src/tools/files.ts:101 | model | common | c |  |
| `tool:fs_guard` | {0} (refusal text from Guard) \| could not read the file: {0} | core/crates/tools/src/fs_guard.rs:85 | app/src/tools/files.ts:101 | model | common | c |  |
| `tool:git` | This folder is not a git repository. \| Git is not installed. \| Git could not read the repository: {error} | core/crates/tools/src/git.rs:189 | app/src/tools/git.ts:164 | model | common | c |  |
| `tool:return-path` | TOOL RESULT (<tool>): <error> \| TOOL ERROR (<tool>): <msg> \| TOOL RESULT (<tool>): Failed - <msg> | app/src/tools/registry.ts:404 | app/src/chat/WorkBlock.tsx:507 | model | common | c |  |
| `tool:shell` | The sandbox is not available, so the command was not run. \| {0} is not installed on this computer. | core/crates/tools/src/shell.rs:45 | app/src/tools/commands.ts:181 | model | common | c |  |
| `tool:skills` | There is no skill called \"{0}\". \| The {0} skill is switched off. \| That skill could not be read. | core/crates/tools/src/skills.rs:129 | app/src/tools/skills.ts:66 | model | occasional | c |  |
| `tool:spawn` | could not start {program}: {source} \| could not wait for the process: {0} | core/crates/tools/src/spawn.rs:320 | app/src/tools/commands.ts:181 | model | occasional | c |  |
| `tool:tasks` | There is no task {0} in this chat. Use task_list to see them. \| This chat already has {MAX_RUNNING} tasks running. | core/crates/tools/src/tasks.rs:37 | app/src/tools/tasks.ts:99 | model | common | c |  |
| `tool:web-fetch` | request timed out \| {0} (page.reason) \| That address cannot be opened. \| human-verification challenge text | core/crates/web/src/http.rs:49 | app/src/tools/builtin.ts:250 | model | common | c |  |
| `tool:web-search` | {name} returned {status} \| blocked: {0} \| invalid body \| The search could not be run (reason). \| No results for \"{query}\". | core/crates/web/src/search/parse.rs:16 | app/src/tools/builtin.ts:144 | model | common | c |  |
| `EnvError::BadInstanceId` | An instance id names one folder, nothing more | core/crates/providers/src/account/env.rs:46 | unknown | log | internal | d | log only, never shown |
| `EnvError::Forbidden` | {0} never reaches an account runtime | core/crates/providers/src/account/env.rs:48 | unknown | log | internal | d | log only, never shown |
| `None::pub (remote catalog)` | providers.json rejected: {0} | core/crates/providers/src/remote_catalog.rs:42 | unknown | log | occasional | d | log only, never shown |
| `SecretsError::BadLength` | the blob is not a whole number of AES blocks | core/crates/storage/src/secrets.rs:67 | unknown | log | internal | d | log only, never shown |
| `SecretsError::BadPadding` | the blob has wrong padding | core/crates/storage/src/secrets.rs:69 | unknown | log | internal | d | log only, never shown |
| `SecretsError::NotV10` | the blob has no v10 prefix | core/crates/storage/src/secrets.rs:65 | unknown | log | internal | d | log only, never shown |
| `StorageError::Closed` | The chat database is not open. | core/crates/storage/src/lib.rs:62 | app-src-tauri/src/ipc/storage.rs:110 | log | occasional | d | log only, never shown |
| `StorageError::DefaultWorkspace` | The default workspace cannot be removed. | core/crates/storage/src/lib.rs:51 | app-src-tauri/src/ipc/storage.rs:111 | log | occasional | d | log only, never shown |
| `StorageError::Io` | file error: {0} | core/crates/storage/src/lib.rs:43 | app-src-tauri/src/ipc/storage.rs:111 | log | occasional | d | log only, never shown |
| `StorageError::Json` | stored JSON could not be read: {0} | core/crates/storage/src/lib.rs:47 | app-src-tauri/src/ipc/storage.rs:111 | log | internal | d | log only, never shown |
| `StorageError::MessageRoleInvalid` | A message role must be text or a number. | core/crates/storage/src/lib.rs:57 | app-src-tauri/src/ipc/storage.rs:111 | log | internal | d | log only, never shown |
| `StorageError::MessageRoleMissing` | A message needs a role. | core/crates/storage/src/lib.rs:55 | app-src-tauri/src/ipc/storage.rs:111 | log | internal | d | log only, never shown |
| `StorageError::MessagesMissing` | A chat needs a list of messages. | core/crates/storage/src/lib.rs:59 | app-src-tauri/src/ipc/storage.rs:111 | log | internal | d | log only, never shown |
| `StorageError::MetricModelMissing` | A turn needs a model. | core/crates/storage/src/lib.rs:53 | app-src-tauri/src/ipc/storage.rs:555 | log | internal | d | log only, never shown |
| `StorageError::Sql` | database error: {0} | core/crates/storage/src/lib.rs:41 | app-src-tauri/src/ipc/storage.rs:111 | log | occasional | d | log only, never shown |
| `StorageError::WorkspaceIdMissing` | A workspace needs an id. | core/crates/storage/src/lib.rs:49 | app-src-tauri/src/ipc/storage.rs:111 | log | internal | d | log only, never shown |
| `StorageError::Zip` | archive error: {0} | core/crates/storage/src/lib.rs:45 | app-src-tauri/src/ipc/storage.rs:111 | log | internal | d | log only, never shown |
| `VaultError` | the blob is too short | app-src-tauri/src/secrets/vault.rs:60 | unknown | log | internal | d | log only, never shown |
| `storage:diag-log` | {storage error text} | app-src-tauri/src/ipc/storage.rs:113 | log-only | log | common | d | log only, never shown |
| `AgentError::Pattern` | regex did not compile: {0} | core/crates/agent/src/lib.rs:32 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `AgentError::Unsupported` | unsupported regex syntax in {pattern}: {reason} | core/crates/agent/src/lib.rs:29 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `EnvError::UnknownRuntime` | Unknown account runtime: {0} | core/crates/providers/src/account/env.rs:44 | app-src-tauri/src/ipc/providers/account.rs:255 | app | internal | d | should not happen; the generic entry covers it if it does |
| `None::pub (registry)` | {0} | core/crates/providers/src/registry.rs:39 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `OfficeError::ColumnOutOfBounds` | Out of bounds. Invalid column letter: {0} | core/crates/documents/src/office_error.rs:24 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `OfficeError::HtmlBody` | HTML content needs the HTML writers | core/crates/documents/src/office_error.rs:40 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `OfficeError::InvalidDate` | Invalid time value | core/crates/documents/src/office_error.rs:30 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `OfficeError::SharedStringMissing` | Cannot read properties of undefined (reading 'richText') | core/crates/documents/src/office_error.rs:27 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `Reading::NotSetupPath` | not a setup path: {0} | core/crates/storage/src/onboarding.rs:73 | app-src-tauri/src/storage/onboarding.rs:32 | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `account-access-denied` | (no text: no BY_KIND entry) | core/crates/providers/src/types.rs:277 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `mcp:no-command` | Draggy has no command for that server. | core/crates/mcp/src/server.rs:690 | app/src/settings/McpPanel.tsx:339 | app | internal | d | should not happen; the generic entry covers it if it does |
| `mcp:remote-not-remote` | That server is not a remote one. | app-src-tauri/src/ipc/mcp.rs:243 | app/src/extensions/RemoteServers.tsx:118 | unknown | internal | d | should not happen; the generic entry covers it if it does |

### CLI, API, ACP

| Key | English text or pattern | Raised at | Shown at | Sees it | Freq | Group | Entry |
|---|---|---|---|---|---|---|---|
| `cli:model#invalid-key` | Invalid API key for {provider}. | core/crates/cli/src/model.rs:498 | core/crates/cli/src/run.rs:131 | terminal | common | a' | provider-invalid-key |
| `cli:model#http-status` | {provider} answered HTTP {status}: {error} | core/crates/cli/src/model.rs:501 | core/crates/cli/src/run.rs:131 | terminal | common | a' | provider-unknown-error |
| `print:ProviderError` | {passthrough: ProviderError Display = message, else Debug of ErrorKind e.g. NoCredit, RateLimited} | core/crates/providers/src/types.rs:240 | core/crates/cli/src/model.rs:476 | terminal | common | a' | provider-unknown-error |
| `cli:model#broke-mid-answer` | The connection broke mid-answer: {chain(error)} | core/crates/cli/src/model.rs:288 | core/crates/cli/src/run.rs:131 | terminal | occasional | a' | provider-unreachable |
| `cli:model#unreachable` | Could not reach {base_url}: {chain(error)} | core/crates/cli/src/model.rs:256 | core/crates/cli/src/run.rs:131 | terminal | common | a' | provider-unreachable |
| `api:400#completion-error` | {passthrough: CompletionError Display} | core/crates/api/src/server.rs:1386 | core/crates/api/src/server.rs:1386 | unknown | common | b | api-server-refused |
| `api:400#completion-error-b` | {passthrough: CompletionError Display} | core/crates/api/src/server.rs:1409 | core/crates/api/src/server.rs:1409 | unknown | common | b | api-server-refused |
| `api:400#dialect-passthrough` | {passthrough: dialect/messages/responses/ollama to_chat String, e.g. input needs at least one item.} | core/crates/api/src/server.rs:1328 | core/crates/api/src/server.rs:1328 | unknown | occasional | b | api-server-refused |
| `api:401#bad-key` | Missing or wrong API key. | core/crates/api/src/server.rs:456 | core/crates/api/src/server.rs:456 | unknown | common | b | api-server-refused |
| `api:403#not-loopback` | This endpoint only answers on 127.0.0.1. | core/crates/api/src/server.rs:431 | core/crates/api/src/server.rs:431 | unknown | occasional | b | api-server-refused |
| `api:403#web-page` | Requests from web pages are not accepted. | core/crates/api/src/server.rs:419 | core/crates/api/src/server.rs:419 | unknown | occasional | b | api-server-refused |
| `api:404#model-missing` | The model '{id}' does not exist. | core/crates/api/src/server.rs:1599 | core/crates/api/src/server.rs:1599 | unknown | occasional | b | api-server-refused |
| `api:404#model-missing-routes` | model '{name}' not found | core/crates/api/src/routes.rs:345 | core/crates/api/src/routes.rs:345 | unknown | occasional | b | api-server-refused |
| `api:404#paths` | Only /v1/chat/completions and /v1/models are served here. | core/crates/api/src/server.rs:1261 | core/crates/api/src/server.rs:1261 | unknown | occasional | b | api-server-refused |
| `api:429#busy` | Draggy is already answering other requests. Try again shortly. | core/crates/api/src/server.rs:1531 | core/crates/api/src/server.rs:1531 | unknown | occasional | b | api-server-refused |
| `api:500#backend-passthrough` | {passthrough: BackendError.message} | core/crates/api/src/server.rs:1647 | core/crates/api/src/server.rs:1647 | unknown | occasional | b | api-server-refused |
| `api:500#model-list-failed` | The model list failed. | core/crates/api/src/routes.rs:309 | core/crates/api/src/routes.rs:309 | unknown | occasional | b | api-server-refused |
| `api:500#model-mode-unavailable` | Model mode is not available here. | core/crates/api/src/server.rs:114 | core/crates/api/src/server.rs:1647 | unknown | occasional | b | api-server-refused |
| `api:500#reply-failed` | The reply failed. | core/crates/api/src/server.rs:1655 | core/crates/api/src/server.rs:1655 | unknown | occasional | b | api-server-refused |
| `api:500#search-model-asked` | The model kept asking to search. | core/crates/api/src/search.rs:168 | core/crates/api/src/server.rs:2005 | unknown | occasional | b | api-server-refused |
| `api:502#reply-unreadable` | The model's reply could not be read. | core/crates/api/src/server.rs:1987 | core/crates/api/src/server.rs:1987 | unknown | occasional | b | api-server-refused |
| `print:BackendError` | {passthrough: BackendError.message String} | core/crates/api/src/server.rs:285 | core/crates/api/src/server.rs:1647 | unknown | common | b | api-server-refused |
| `cli:sandbox#download-fail` | {url}: {error} | core/crates/cli/src/sandbox.rs:340 | core/crates/cli/src/sandbox.rs:251 | terminal | occasional | b | download-failed |
| `api:413#too-large` | The request is too large. | core/crates/api/src/server.rs:1270 | core/crates/api/src/server.rs:1270 | unknown | occasional | b | file-too-large |
| `cli:run#git-off-notice` | {passthrough: GitOff Display} | core/crates/cli/src/run.rs:220 | core/crates/cli/src/run.rs:222 | terminal | occasional | b | git-turned-off |
| `print:GitOff#unpinned` | Draggy's git stays off for this project: {path} is a git repository a sandbox may have made, and none was pinned when the sandbox started. R | core/crates/tools/src/vm/git_guard.rs:283 | core/crates/cli/src/main.rs:348 | terminal | occasional | b | git-turned-off |
| `print:GitOff#unreadable` | Draggy's git stays off: {file} could not be read ({error}), so Draggy cannot tell which git folders a sandbox made. Remove that file to turn | core/crates/tools/src/vm/git_guard.rs:288 | core/crates/cli/src/main.rs:348 | terminal | occasional | b | git-turned-off |
| `api:502#wrong-vector-count` | The embedding model returned the wrong number of vectors. | core/crates/api/src/routes.rs:68 | core/crates/api/src/routes.rs:68 | unknown | occasional | b | library-indexing-failed |
| `cli:model#no-address` | `{id}` has no default address. Pass --base-url. | core/crates/cli/src/model.rs:79 | core/crates/cli/src/run.rs:94 | terminal | occasional | b | provider-no-key |
| `cli:model#no-api-key` | No API key for `{id}`. Set DRAGGY_API_KEY or {KEY_VAR}. | core/crates/cli/src/model.rs:91 | core/crates/cli/src/run.rs:94 | terminal | common | b | provider-no-key |
| `cli:model#signs-in` | `{id}` signs in through the app, which the CLI cannot do. Use a provider with an API key. | core/crates/cli/src/model.rs:72 | core/crates/cli/src/run.rs:94 | terminal | occasional | b | provider-no-key |
| `cli:model#unknown-provider` | Unknown provider `{provider}`. | core/crates/cli/src/model.rs:66 | core/crates/cli/src/run.rs:94 | terminal | common | b | provider-no-key |
| `cli:run#sandbox-reason` | commands run on this computer, not in the sandbox: {reason}. | core/crates/cli/src/run.rs:288 | core/crates/cli/src/run.rs:288 | terminal | occasional | b | sandbox-did-not-start |
| `print:sandbox::Unavailable#kvm-denied` | this user cannot open /dev/kvm; add yourself to the kvm group | core/crates/cli/src/sandbox.rs:137 | core/crates/cli/src/sandbox.rs:232 | terminal | occasional | b | sandbox-kvm-permission |
| `cli:sandbox#needs-wsl` | {unavailable reason}; `draggy sandbox install` sets it up, which needs administrator rights and a restart, then downloads the sandbox ({MB}  | core/crates/cli/src/sandbox.rs:121 | core/crates/cli/src/sandbox.rs:232 | terminal | occasional | b | sandbox-needs-wsl |
| `print:sandbox::Unavailable#no-wsl` | WSL is not installed | core/crates/cli/src/sandbox.rs:150 | core/crates/cli/src/sandbox.rs:232 | terminal | occasional | b | sandbox-needs-wsl |
| `print:sandbox::Unavailable#restart-pending` | WSL works once Windows restarts; restart, then run `draggy sandbox install` again | core/crates/cli/src/sandbox.rs:157 | core/crates/cli/src/sandbox.rs:232 | terminal | occasional | b | sandbox-needs-wsl |
| `print:sandbox::Unavailable#wsl-old` | WSL is too old for containers | core/crates/cli/src/sandbox.rs:151 | core/crates/cli/src/sandbox.rs:232 | terminal | occasional | b | sandbox-needs-wsl |
| `cli:sandbox#already-not-ready` | {reason}. | core/crates/cli/src/sandbox.rs:282 | core/crates/cli/src/sandbox.rs:251 | terminal | occasional | b | sandbox-not-installed |
| `cli:sandbox#not-set-up` | the sandbox is not set up yet; `draggy sandbox install` downloads it ({MB} MB) | core/crates/cli/src/sandbox.rs:117 | core/crates/cli/src/sandbox.rs:232 | terminal | common | b | sandbox-not-installed |
| `cli:sandbox#nothing-installed` | Nothing was installed. | core/crates/cli/src/sandbox.rs:320 | core/crates/cli/src/sandbox.rs:251 | terminal | occasional | b | sandbox-not-installed |
| `cli:sandbox#status-line` | {NOT_READY}: {reason}. | core/crates/cli/src/sandbox.rs:232 | core/crates/cli/src/sandbox.rs:232 | terminal | common | b | sandbox-not-installed |
| `print:sandbox::Unavailable#no-launcher` | draggy-sandbox is not next to draggy; set DRAGGY_SANDBOX_LAUNCHER to it | core/crates/cli/src/sandbox.rs:140 | core/crates/cli/src/sandbox.rs:232 | terminal | occasional | b | sandbox-not-installed |
| `print:sandbox::Unavailable#no-libkrun` | libkrun is not in a krun folder next to draggy; set DRAGGY_KRUN_LIB_DIR to its folder | core/crates/cli/src/sandbox.rs:142 | core/crates/cli/src/sandbox.rs:232 | terminal | occasional | b | sandbox-not-installed |
| `print:sandbox::Unavailable#no-zstd` | the sandbox is not set up yet, and zstd, which unpacks its download, is not installed | core/crates/cli/src/sandbox.rs:147 | core/crates/cli/src/sandbox.rs:232 | terminal | occasional | b | sandbox-not-installed |
| `print:sandbox::Unavailable#arch` | the sandbox does not run on this processor | core/crates/cli/src/sandbox.rs:132 | core/crates/cli/src/sandbox.rs:232 | terminal | occasional | b | sandbox-unsupported-system |
| `print:sandbox::Unavailable#no-kvm` | /dev/kvm is missing; turn on virtualization in the firmware settings | core/crates/cli/src/sandbox.rs:134 | core/crates/cli/src/sandbox.rs:232 | terminal | common | b | sandbox-virtualization-off |
| `print:sandbox::Unavailable#no-virt` | WSL cannot start its VM; turn on virtualization in the firmware settings and Virtual Machine Platform in Windows features | core/crates/cli/src/sandbox.rs:153 | core/crates/cli/src/sandbox.rs:232 | terminal | occasional | b | sandbox-virtualization-off |
| `api:400#embeddings-passthrough` | {passthrough: embeddings.rs String, e.g. input must not be empty.} | core/crates/api/src/routes.rs:364 | core/crates/api/src/routes.rs:364 | unknown | occasional | b | terminal-unavailable |
| `acp:-32602#session-usage` | {passthrough: Refused::Usage message from Session::open} | core/crates/cli/src/acp.rs:315 | core/crates/cli/src/acp.rs:256 | app | common | b | unexpected-error |
| `acp:-32603#turn-failed` | {passthrough: TurnError/provider text} default The turn failed. | core/crates/cli/src/acp.rs:500 | core/crates/cli/src/acp.rs:389 | app | common | b | unexpected-error |
| `cli:run#network-no-sandbox` | {passthrough: sandbox::open reason} | core/crates/cli/src/run.rs:281 | core/crates/cli/src/run.rs:94 | terminal | occasional | b | unexpected-error |
| `cli:run#refused-usage` | {passthrough: Refused::Usage message from model::resolve / project_folder / sandbox reason} | core/crates/cli/src/run.rs:94 | core/crates/cli/src/run.rs:95 | terminal | common | b | unexpected-error |
| `cli:turn#failed-line` | {passthrough: Summary.error = TurnError Display or provider error text} | core/crates/cli/src/run.rs:599 | core/crates/cli/src/run.rs:131 | terminal | common | b | unexpected-error |
| `print:TurnError` | {passthrough: TurnError Display: Engine(s) or Model(s) passes inner text} | core/crates/agent/src/agent_loop.rs:653 | core/crates/cli/src/run.rs:131 | terminal | common | b | unexpected-error |
| `acp:-32002#unknown-session` | Unknown session `{id}`. | core/crates/cli/src/acp.rs:337 | core/crates/cli/src/acp.rs:377 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `acp:-32600#init-first` | Send initialize before anything else. | core/crates/cli/src/acp.rs:248 | core/crates/cli/src/acp.rs:256 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `acp:-32600#prompt-busy` | A prompt is already running in this session. | core/crates/cli/src/acp.rs:352 | core/crates/cli/src/acp.rs:363 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `acp:-32601#method` | Method not found: {method} | core/crates/cli/src/acp.rs:252 | core/crates/cli/src/acp.rs:256 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `acp:-32602#content-type` | Content of type {type} is not supported; send text. | core/crates/cli/src/acp.rs:433 | core/crates/cli/src/acp.rs:363 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `acp:-32602#cwd-not-absolute` | session/new needs an absolute cwd. | core/crates/cli/src/acp.rs:299 | core/crates/cli/src/acp.rs:256 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `acp:-32602#cwd-not-folder` | session/new: the cwd {cwd} is not a folder. | core/crates/cli/src/acp.rs:304 | core/crates/cli/src/acp.rs:256 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `acp:-32602#no-text` | session/prompt needs some text. | core/crates/cli/src/acp.rs:441 | core/crates/cli/src/acp.rs:363 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `acp:-32602#prompt-array` | session/prompt needs a prompt array. | core/crates/cli/src/acp.rs:420 | core/crates/cli/src/acp.rs:363 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `acp:-32603#timeout` | {notice}: Stopped after {secs} s (--timeout). default Timed out. | core/crates/cli/src/acp.rs:499 | core/crates/cli/src/acp.rs:389 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `acp:-32700#parse` | Parse error | core/crates/cli/src/acp.rs:215 | core/crates/cli/src/acp.rs:215 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `acp:notice#mcp-ignored` | MCP servers from the editor are not supported; {n} ignored. | core/crates/cli/src/acp.rs:310 | core/crates/cli/src/acp.rs:310 | terminal | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `acp:notice#permission-refused` | The editor refused a permission request: {message} | core/crates/cli/src/acp.rs:662 | core/crates/cli/src/acp.rs:662 | terminal | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `acp:stop#cancelled` | stopReason cancelled | core/crates/cli/src/acp.rs:498 | core/crates/cli/src/acp.rs:389 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `acp:stop#max-tokens` | stopReason max_tokens | core/crates/cli/src/acp.rs:496 | core/crates/cli/src/acp.rs:389 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `acp:stop#max-turn-requests` | stopReason max_turn_requests | core/crates/cli/src/acp.rs:497 | core/crates/cli/src/acp.rs:389 | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `api:400#invalid-json` | The body is not valid JSON. | core/crates/api/src/server.rs:1272 | core/crates/api/src/server.rs:1272 | unknown | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `api:400#prompt-required` | The prompt is required. | core/crates/api/src/routes.rs:88 | core/crates/api/src/routes.rs:88 | unknown | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `api:400#routes-body` | The body must be a JSON object. | core/crates/api/src/routes.rs:30 | core/crates/api/src/routes.rs:30 | unknown | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `cli:run#cwd` | --cwd {folder} is not a folder. | core/crates/cli/src/run.rs:428 | core/crates/cli/src/main.rs:385 | terminal | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `cli:run#no-host-commands` | commands are left out: on Windows the CLI runs them only in the sandbox | core/crates/cli/src/run.rs:45 | core/crates/cli/src/run.rs:283 | terminal | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `cli:run#stdout-closed` | Stopped: stdout was closed. | core/crates/cli/src/run.rs:140 | core/crates/cli/src/run.rs:140 | terminal | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `cli:run#yolo-network` | --network does nothing with --mode yolo: commands run on this computer, not in the sandbox VM. | core/crates/cli/src/run.rs:47 | core/crates/cli/src/run.rs:276 | terminal | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `cli:sandbox#network-not-linux` | --network needs the command sandbox, which runs only on Linux for now | core/crates/cli/src/sandbox_none.rs:25 | core/crates/cli/src/run.rs:281 | terminal | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `cli:sandbox#only-linux` | draggy: the command sandbox runs only on Linux for now. | core/crates/cli/src/sandbox_none.rs:10 | core/crates/cli/src/sandbox_none.rs:32 | terminal | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `cli:turn#cancelled` | Stopped by Ctrl-C. | core/crates/cli/src/run.rs:611 | core/crates/cli/src/run.rs:134 | terminal | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `cli:turn#length` | Stopped: an answer hit the length limit. | core/crates/cli/src/run.rs:614 | core/crates/cli/src/run.rs:134 | terminal | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `cli:turn#max-turns` | Stopped after {n} model requests (--max-turns). | core/crates/cli/src/run.rs:607 | core/crates/cli/src/run.rs:134 | terminal | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `cli:turn#timeout` | Stopped after {secs} s (--timeout). | core/crates/cli/src/run.rs:603 | core/crates/cli/src/run.rs:134 | terminal | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `cli:usage#acp-args` | `draggy acp` takes no prompt, --output or --cwd: the editor sends the prompts and the folder. | core/crates/cli/src/main.rs:276 | core/crates/cli/src/main.rs:385 | terminal | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `cli:usage#empty-prompt` | The prompt is empty. Pass it as words, or use `-` to read stdin. | core/crates/cli/src/main.rs:289 | core/crates/cli/src/main.rs:385 | terminal | common | b-x | input check or stop notice that names its own fix, for the p |
| `cli:usage#missing-command` | Missing command. Try `draggy run "your prompt"`. | core/crates/cli/src/main.rs:192 | core/crates/cli/src/main.rs:385 | terminal | common | b-x | input check or stop notice that names its own fix, for the p |
| `cli:usage#mode` | --mode must be plan, ask, accept-edits or yolo, not `{other}` | core/crates/cli/src/main.rs:163 | core/crates/cli/src/main.rs:385 | terminal | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `cli:usage#mode-turbo` | --mode turbo needs the command sandbox the app sets up, which the CLI does not have yet. Use yolo to run commands without asking. | core/crates/cli/src/main.rs:159 | core/crates/cli/src/main.rs:385 | terminal | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `cli:usage#output` | --output must be text, json or stream-json, not `{other}` | core/crates/cli/src/main.rs:174 | core/crates/cli/src/main.rs:385 | terminal | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `cli:usage#positive` | {flag} must be {what}, not `{text}` | core/crates/cli/src/main.rs:148 | core/crates/cli/src/main.rs:385 | terminal | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `cli:usage#sandbox-args` | Use `draggy sandbox` or `draggy sandbox install [--from <dir>]`. | core/crates/cli/src/main.rs:339 | core/crates/cli/src/main.rs:385 | terminal | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `cli:usage#stdin-read` | Could not read stdin: {error} | core/crates/cli/src/main.rs:284 | core/crates/cli/src/main.rs:385 | terminal | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `cli:usage#temperature` | --temperature must be between 0 and 2, not `{text}` | core/crates/cli/src/main.rs:256 | core/crates/cli/src/main.rs:385 | terminal | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `cli:usage#tools-empty` | --tools needs `all`, `none` or tool names. | core/crates/cli/src/tools.rs:133 | core/crates/cli/src/main.rs:385 | terminal | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `cli:usage#tools-unknown` | Unknown tool `{name}`. The tools are {list}. | core/crates/cli/src/tools.rs:124 | core/crates/cli/src/main.rs:385 | terminal | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `cli:usage#unknown-command` | Unknown command `{other}`. Try `draggy run`. | core/crates/cli/src/main.rs:191 | core/crates/cli/src/main.rs:385 | terminal | common | b-x | input check or stop notice that names its own fix, for the p |
| `cli:usage#unknown-option` | Unknown option `{arg}`. | core/crates/cli/src/main.rs:268 | core/crates/cli/src/main.rs:385 | terminal | common | b-x | input check or stop notice that names its own fix, for the p |
| `cli:usage#words-and-stdin` | Give the prompt as words or as `-`, not both. | core/crates/cli/src/main.rs:281 | core/crates/cli/src/main.rs:385 | terminal | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `exit:0` | (no message) run finished done; help/version; sandbox status/install ok; acp ended normally | core/crates/cli/src/run.rs:576 | core/crates/cli/src/main.rs:371 | terminal | common | b-x | input check or stop notice that names its own fix, for the p |
| `exit:1` | (see rows with exit=1) run failed: provider/engine error, stdout closed, runtime start failure | core/crates/cli/src/run.rs:599 | core/crates/cli/src/run.rs:131 | terminal | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `exit:1#sandbox` | (see sandbox rows) sandbox status/install error, or non-Linux sandbox command | core/crates/cli/src/sandbox.rs:237 | core/crates/cli/src/sandbox.rs:236 | terminal | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `exit:130` | Stopped by Ctrl-C. | core/crates/cli/src/run.rs:611 | core/crates/cli/src/run.rs:134 | terminal | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `exit:2` | (see cli:usage rows) bad arguments, or refused before the run started (no API key, unknown provider, --cwd not a folder) | core/crates/cli/src/main.rs:386 | core/crates/cli/src/main.rs:385 | terminal | common | b-x | input check or stop notice that names its own fix, for the p |
| `exit:3` | (see notice Length row) answer hit the model's length limit | core/crates/cli/src/run.rs:614 | core/crates/cli/src/run.rs:134 | terminal | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `exit:4` | (see notice Timeout row) run hit --timeout | core/crates/cli/src/run.rs:603 | core/crates/cli/src/run.rs:134 | terminal | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `exit:5` | (see notice MaxTurns row) run hit --max-turns model requests | core/crates/cli/src/run.rs:607 | core/crates/cli/src/run.rs:134 | terminal | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `print:CompletionError#BadContent` | messages[{index}].content must be a string or an array of text parts. | core/crates/api/src/server.rs:350 | core/crates/api/src/server.rs:1409 | unknown | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `print:CompletionError#BadModelRole` | messages[{index}].role must be system, developer, user, assistant or tool. | core/crates/api/src/server.rs:354 | core/crates/api/src/server.rs:1386 | unknown | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `print:CompletionError#BadRole` | messages[{index}].role must be system, user or assistant. | core/crates/api/src/server.rs:346 | core/crates/api/src/server.rs:1409 | unknown | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `print:CompletionError#NoMessages` | messages must be a non-empty array. | core/crates/api/src/server.rs:344 | core/crates/api/src/server.rs:1409 | unknown | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `print:CompletionError#NoUser` | messages needs at least one user message. | core/crates/api/src/server.rs:352 | core/crates/api/src/server.rs:1409 | unknown | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `print:CompletionError#NotObject` | The body must be a JSON object. | core/crates/api/src/server.rs:342 | core/crates/api/src/server.rs:1409 | unknown | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `print:CompletionError#NotText` | messages[{index}] has a part that is not text, which this endpoint does not take yet. | core/crates/api/src/server.rs:348 | core/crates/api/src/server.rs:1409 | unknown | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `api:search#error-unavailable` | unavailable | core/crates/api/src/search.rs:224 | core/crates/api/src/search.rs:224 | model | occasional | c |  |
| `print:GitOff#norepo` | This folder is not a git repository. | core/crates/tools/src/vm/git_guard.rs:293 | unknown | model | occasional | c |  |
| `tool:dispatch#no-tool` | TOOL ERROR: There is no tool called "{name}". Available tools: {list}. | core/crates/cli/src/tools.rs:251 | core/crates/cli/src/tools.rs:246 | model | occasional | c |  |
| `tool:edit_file#io` | TOOL RESULT (edit_file): {passthrough: fs/editor error} | core/crates/cli/src/tools.rs:420 | core/crates/cli/src/tools.rs:420 | model | occasional | c |  |
| `tool:edit_file#io-local` | TOOL RESULT (edit_file): {passthrough: fs error} | core/crates/cli/src/tools.rs:437 | core/crates/cli/src/tools.rs:437 | model | occasional | c |  |
| `tool:editor#refused` | The editor refused: {error message or no reason given} | core/crates/cli/src/acp.rs:712 | core/crates/cli/src/acp.rs:711 | model | occasional | c |  |
| `tool:editor#stopped` | The turn was stopped before the editor answered. | core/crates/cli/src/acp.rs:715 | core/crates/cli/src/acp.rs:715 | model | occasional | c |  |
| `tool:git_diff#error` | TOOL RESULT (git_diff): {passthrough: git error} | core/crates/cli/src/tools.rs:609 | core/crates/cli/src/tools.rs:609 | model | occasional | c |  |
| `tool:git_status#not-installed` | TOOL RESULT (git_status): Git is not installed on this computer. | core/crates/cli/src/tools.rs:526 | core/crates/cli/src/tools.rs:526 | model | occasional | c |  |
| `tool:git_status#not-repo` | TOOL RESULT (git_status): This project folder is not a git repository. | core/crates/cli/src/tools.rs:529 | core/crates/cli/src/tools.rs:529 | model | occasional | c |  |
| `tool:git_status#read-error` | TOOL RESULT (git_status): Git could not read the repository: {error} | core/crates/cli/src/tools.rs:536 | core/crates/cli/src/tools.rs:536 | model | occasional | c |  |
| `tool:read_file#io` | TOOL RESULT (read_file): {passthrough: editor/fs error} | core/crates/cli/src/tools.rs:335 | core/crates/cli/src/tools.rs:335 | model | occasional | c |  |
| `tool:read_file#not-text` | That file is not text. | core/crates/cli/src/tools.rs:319 | core/crates/cli/src/tools.rs:310 | model | occasional | c |  |
| `tool:read_file#too-big` | That file is {n} KB, over the {max} KB a single read allows. Ask for part of it instead. | core/crates/cli/src/tools.rs:313 | core/crates/cli/src/tools.rs:310 | model | occasional | c |  |
| `tool:recycler#no-delete` | the CLI does not delete files: {path} | core/crates/cli/src/tools.rs:292 | core/crates/cli/src/tools.rs:292 | model | occasional | c |  |
| `tool:run_command#background` | TOOL RESULT (run_command): Background commands are not available here. Run it in the foreground, with timeout_seconds if it is slow. | core/crates/cli/src/tools.rs:444 | core/crates/cli/src/tools.rs:444 | model | occasional | c |  |
| `tool:run_command#could-not-run` | TOOL RESULT (run_command): Could not run the command. {passthrough: ShellError Display} | core/crates/cli/src/tools.rs:486 | core/crates/cli/src/tools.rs:486 | model | occasional | c |  |
| `tool:run_command#nonzero` | TOOL RESULT (run_command): {status}{cut} then the command output | core/crates/cli/src/tools.rs:519 | core/crates/cli/src/tools.rs:519 | model | common | c |  |
| `tool:run_command#user-stopped` | TOOL RESULT (run_command): The user stopped the command. | core/crates/cli/src/tools.rs:491 | core/crates/cli/src/tools.rs:491 | model | occasional | c |  |
| `tool:write_file#io` | TOOL RESULT (write_file): {passthrough: fs error} | core/crates/cli/src/tools.rs:369 | core/crates/cli/src/tools.rs:369 | model | occasional | c |  |
| `tool:write_file#io-local` | TOOL RESULT (write_file): {passthrough: fs error} | core/crates/cli/src/tools.rs:385 | core/crates/cli/src/tools.rs:385 | model | occasional | c |  |
| `acp:io#closed` | closed | core/crates/cli/src/acp.rs:54 | unknown | log | internal | d | log only, never shown |
| `acp:-32600#invalid-message` | Invalid request: a message needs a method, or a result or error. | core/crates/cli/src/acp.rs:237 | core/crates/cli/src/acp.rs:256 | app | internal | d | should not happen; the generic entry covers it if it does |
| `acp:-32603#panic` | The turn stopped on an internal error. | core/crates/cli/src/acp.rs:384 | core/crates/cli/src/acp.rs:389 | app | internal | d | should not happen; the generic entry covers it if it does |
| `acp:-32603#poisoned` | poisoned | core/crates/cli/src/acp.rs:348 | core/crates/cli/src/acp.rs:377 | app | internal | d | should not happen; the generic entry covers it if it does |
| `acp:-32603#session-failed` | {passthrough: Refused::Failed message from Session::open} | core/crates/cli/src/acp.rs:316 | core/crates/cli/src/acp.rs:256 | app | internal | d | should not happen; the generic entry covers it if it does |
| `acp:startup#runtime` | Could not start the runtime: {error} | core/crates/cli/src/acp.rs:157 | core/crates/cli/src/acp.rs:157 | terminal | internal | d | should not happen; the generic entry covers it if it does |
| `api:500#server-error` | The server hit an error. | core/crates/api/src/server.rs:1560 | core/crates/api/src/server.rs:1560 | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `cli:model#http-client` | Could not start the HTTP client: {chain(error)} | core/crates/cli/src/model.rs:125 | core/crates/cli/src/run.rs:98 | terminal | internal | d | should not happen; the generic entry covers it if it does |
| `cli:run#refused-failed` | {passthrough: Refused::Failed message from model::client} | core/crates/cli/src/run.rs:98 | core/crates/cli/src/run.rs:99 | terminal | internal | d | should not happen; the generic entry covers it if it does |
| `cli:run#runtime` | draggy: Could not start the runtime: {chain(error)} | core/crates/cli/src/run.rs:86 | core/crates/cli/src/run.rs:85 | terminal | internal | d | should not happen; the generic entry covers it if it does |
| `cli:sandbox#app-data` | {passthrough: app_data::data_dir error} | core/crates/cli/src/sandbox.rs:90 | core/crates/cli/src/sandbox.rs:236 | terminal | internal | d | should not happen; the generic entry covers it if it does |
| `cli:sandbox#download-too-big` | {url}: sent more than the pinned {size} bytes | core/crates/cli/src/sandbox.rs:352 | core/crates/cli/src/sandbox.rs:251 | terminal | internal | d | should not happen; the generic entry covers it if it does |
| `cli:sandbox#runtime` | Could not start the runtime: {error} | core/crates/cli/src/sandbox.rs:207 | core/crates/cli/src/sandbox.rs:236 | terminal | internal | d | should not happen; the generic entry covers it if it does |
| `cli:sandbox#wsl-failed` | WSL failed: {error} | core/crates/cli/src/sandbox.rs:126 | core/crates/cli/src/sandbox.rs:232 | terminal | internal | d | should not happen; the generic entry covers it if it does |
| `cli:sandbox#wsl-only-windows` | WSL is only for Windows. | core/crates/cli/src/sandbox.rs:265 | core/crates/cli/src/sandbox.rs:236 | terminal | internal | d | should not happen; the generic entry covers it if it does |
| `exit:1#startup-git` | (see print:GitOff not fatal) appdata path error at startup | core/crates/cli/src/main.rs:366 | core/crates/cli/src/main.rs:365 | terminal | internal | d | should not happen; the generic entry covers it if it does |

### Engines, models, images

| Key | English text or pattern | Raised at | Shown at | Sees it | Freq | Group | Entry |
|---|---|---|---|---|---|---|---|
| `kind:account-limit-reached` | {provider} has used up the plan's allowance for now (with resetsAt: until {time}). | core/crates/providers/src/types.rs:275 | app/src/agent/agentLoop.ts:1810; map: BY_KIND | app | common | a | account-limit-reached |
| `kind:account-runtime-unavailable` | {provider} could not be started on this computer. Try again in a moment. | core/crates/providers/src/types.rs:271 (also app/src-tauri/src/ipc/pro | app/src/providers/ProviderRows.tsx:210; map: BY_KIND | app | occasional | a | account-runtime-unavailable |
| `kind:account-signed-out` | {provider} is signed out. Sign in again in Settings, under Providers. | core/crates/providers/src/types.rs:273 | app/src/providers/ProviderRows.tsx:210; map: BY_KIND | app | common | a | account-signed-out |
| `kind:another-model` | Another model was started before this one finished loading | core/crates/engine/src/llama_process.rs:372; app/src-tauri/src/engines | app/src/agent/agentLoop.ts:1727 (engineFailure); map: BY_KIND | app | occasional | a | another-model-started |
| `kind:colibri-blocked` | Windows blocked the colibri engine from starting [Rust English text] | app/src-tauri/src/engines/colibri.rs:657 (blocked_failure; also Permis | app/src/agent/agentLoop.ts:1727 (engineFailure); map: BY_KIND | app | occasional | a | colibri-blocked-by-windows |
| `kind:colibri-io` | colibri could not read {model} from the drive. (renderer text) | app/src-tauri/src/engines/colibri.rs:585 (from gateway kind=io) | app/src/agent/agentLoop.ts:1727 (engineFailure); map: BY_KIND | app | occasional | a | colibri-disk-read |
| `kind:colibri-format` | (renderer text) The files of {model} are not in a format colibri can read. | app/src-tauri/src/engines/colibri.rs:586 (from gateway kind=format) | app/src/agent/agentLoop.ts:1727 (engineFailure); map: BY_KIND | app | occasional | a | colibri-model-format |
| `kind:colibri-nomem` | {model} needs more memory than this computer has free. (renderer text; Rust sends only kind + model) | app/src-tauri/src/engines/colibri.rs:584 (from gateway kind=nomem) | app/src/agent/agentLoop.ts:1727 (engineFailure); map: BY_KIND | app | occasional | a | colibri-out-of-memory |
| `kind:colibri-unsupported` | (renderer text) This version of colibri cannot run {model}. | app/src-tauri/src/engines/colibri.rs:587 (from gateway kind=unsupporte | app/src/agent/agentLoop.ts:1727 (engineFailure); map: BY_KIND | app | occasional | a | colibri-unsupported-model |
| `kind:oom (gateway)` | LOAD_FAIL kind=oom from colibri gateway stdout | core/crates/engine/src/colibri_runtime.rs:113-126 (parse); app/src-tau | app/src/agent/agentLoop.ts:1727 as stopped-loading (kind oom never rea | app | occasional | a | engine-stopped-loading |
| `kind:stopped-loading` | The model engine stopped while loading {base} (exit code {code}){suffix} | core/crates/engine/src/llama_process.rs:1007 (also spawn path :394, co | app/src/agent/agentLoop.ts:1727 (engineFailure); map: BY_KIND | app | common | a | engine-stopped-loading |
| `kind:engine-missing` | llama-server binary not found | core/crates/engine/src/llama_process.rs:382; app/src-tauri/src/ipc/ggu | app/src/agent/agentLoop.ts:1727 (engineFailure); map: BY_KIND | app | occasional | a | engine-would-not-start |
| `code:E_CRASH` | The image engine stopped during the job | app/src-tauri/src/engines/sd_server.rs:375 (crashed()) | app/src/tools/image.ts:126 (imageFailure); map: IMAGE_ERRORS | app | occasional | a | image-engine-would-not-start |
| `code:E_ENGINE_START` | The image engine did not start[: {last engine output line}] | app/src-tauri/src/engines/sd_server.rs:92, 130 | app/src/tools/image.ts:126 (imageFailure); map: IMAGE_ERRORS | app | occasional | a | image-engine-would-not-start |
| `code:E_MODEL_HASH` | {filename} did not match its pinned hash | app/src-tauri/src/ipc/sd.rs:318 (install_failure) | app/src/images/pullImageModel.ts:37 (uses error text only, code droppe | app | occasional | a | image-model-damaged |
| `code:E_VRAM` | Not enough memory for this image model (params: needGB) | app/src-tauri/src/ipc/sd.rs:659 | app/src/tools/image.ts:126 (imageFailure); map: IMAGE_ERRORS | app | occasional | a | image-out-of-memory |
| `kind:load-timeout` | {model} took too long to load. Try again, or choose a smaller model. | core/crates/engine/src/llama_process.rs:1026; app/src-tauri/src/engine | app/src/agent/agentLoop.ts:1727 (engineFailure); map: BY_KIND | app | occasional | a | load-timeout |
| `kind:parts-missing` | {base} is one of {total} parts and {count} {verb} missing ({list}). Delete it and download the model again. | core/crates/engine/src/llama_process.rs:353 | app/src/agent/agentLoop.ts:1727 (chat, engineFailure); map: BY_KIND | app | occasional | a | model-parts-missing |
| `kind:port-in-use` | Port {port} is held by another engine serving {served_name}, not {base}. | core/crates/engine/src/llama_process.rs:365 | app/src/agent/agentLoop.ts:1727 (engineFailure); map: BY_KIND | app | occasional | a | port-in-use |
| `kind:provider-context-too-long` | {provider} cannot take a conversation this long for this model. Start a new chat. | core/crates/providers/src/types.rs:257 | app/src/agent/agentLoop.ts:1810; map: BY_KIND | app | occasional | a | provider-context-too-long |
| `kind:provider-invalid-key` | {provider} did not accept the API key. Check it in Settings, under Providers. | core/crates/providers/src/types.rs:261 (also app/src-tauri/src/ipc/pro | app/src/providers/ProviderRows.tsx:210; map: BY_KIND | app | common | a | provider-invalid-key |
| `kind:provider-model-not-found` | {provider} does not offer this model. Choose another one in the model menu. | core/crates/providers/src/types.rs:263 | app/src/providers/ProviderRows.tsx:210; map: BY_KIND | app | occasional | a | provider-model-not-found |
| `kind:provider-no-credit` | {provider} says the account has no credit or quota left. | core/crates/providers/src/types.rs:253 | app/src/providers/ProviderRows.tsx:210; map: BY_KIND | app | common | a | provider-no-credit |
| `kind:provider-rate-limited` | {provider} is limiting requests right now. Wait a moment, then send the message again. | core/crates/providers/src/types.rs:265 | app/src/agent/agentLoop.ts:1810; map: BY_KIND | app | common | a | provider-rate-limited |
| `kind:provider-refused` | {provider} declined to answer this request. | core/crates/providers/src/types.rs:259 | app/src/agent/agentLoop.ts:1810; map: BY_KIND | app | occasional | a | provider-refused |
| `kind:provider-region-unavailable` | {provider} is not available in your country or region. | core/crates/providers/src/types.rs:255 | app/src/agent/agentLoop.ts:1810; map: BY_KIND | app | occasional | a | provider-region-unavailable |
| `kind:provider-unknown-error` | {provider} reported a problem: {text} | core/crates/providers/src/types.rs:267 (also core/crates/providers/src | app/src/agent/agentLoop.ts:1810; app/src/providers/ProviderRows.tsx:21 | app | common | a | provider-unknown-error |
| `kind:provider-unreachable` | {provider} could not be reached. Check the connection, or that the server is running. | core/crates/providers/src/types.rs:269 (also core/crates/providers/src | app/src/providers/ProviderRows.tsx:210; app/src/agent/agentLoop.ts:181 | app | common | a | provider-unreachable |
| `colibri:install#checksum` | Checksum mismatch for {name} | app/src-tauri/src/engines/colibri.rs:201 | ipc/colibri.rs:113 (kind engine-missing, raw error) | app | occasional | a' | engine-would-not-start |
| `colibri:install#no-checksum` | No checksum to verify against | app/src-tauri/src/engines/colibri.rs:194 | ipc/colibri.rs:113 (kind engine-missing, raw error) | app | occasional | a' | engine-would-not-start |
| `colibri:install#no-openai-server` | The colibri archive has no openai_server.py | app/src-tauri/src/engines/colibri.rs:362 | ipc/colibri.rs:113 (kind engine-missing) | app | occasional | a' | engine-would-not-start |
| `colibri:install#not-installed` | colibri is not installed | app/src-tauri/src/ipc/colibri.rs:121 | app/src/agent/agentLoop.ts:1727 via engine-missing kind | app | occasional | a' | engine-would-not-start |
| `colibri:install#release-tag` | Unexpected colibri release tag | app/src-tauri/src/engines/colibri.rs:329 | ipc/colibri.rs:113 (kind engine-missing) | app | occasional | a' | engine-would-not-start |
| `colibri:install#sums-entry` | SHA256SUMS.txt has no entry for {asset} | app/src-tauri/src/engines/colibri.rs:336 | ipc/colibri.rs:113 (kind engine-missing) | app | occasional | a' | engine-would-not-start |
| `colibri:install#url-refused` | URL refused by outbound security policy | app/src-tauri/src/engines/colibri.rs:191, 404 | ipc/colibri.rs:113 (kind engine-missing, raw error) | app | occasional | a' | engine-would-not-start |
| `code:failed` | TTS empty, unsupported or transport error | app/src-tauri/src/ipc/tts.rs:243 (error_code) | app/src/voice/cloudVoice.ts:110 -> conversation.ts:697 | app | occasional | a' | provider-unknown-error |
| `code:http` | provider HTTP error (status is dropped from code) | app/src-tauri/src/images/cloud/mod.rs:72 (Http(status)) | app/src/tools/image.ts:126 raw; map: none | app | occasional | a' | provider-unknown-error |
| `code:http-{status}` | TTS HTTP status from provider (e.g. http-429) | app/src-tauri/src/ipc/tts.rs:244 | app/src/voice/cloudVoice.ts:110 -> conversation.ts:697 | app | occasional | a' | provider-unknown-error |
| `code:malformed` | provider reply not parseable | app/src-tauri/src/images/cloud/mod.rs:74 | app/src/tools/image.ts:126 raw; map: none | app | occasional | a' | provider-unknown-error |
| `code:not-image` | provider reply is not PNG/JPEG/WebP | app/src-tauri/src/images/cloud/mod.rs:75 | app/src/tools/image.ts:126 raw; map: none | app | occasional | a' | provider-unknown-error |
| `code:stalled` | TTS no audio for a while (renderer-made) | app/src/voice/cloudVoice.ts:103 | conversation.ts:697 | app | occasional | a' | provider-unknown-error |
| `code:transport` | provider unreachable or send failed | app/src-tauri/src/images/cloud/mod.rs:73 | app/src/tools/image.ts:126 raw; map: none | app | occasional | a' | provider-unknown-error |
| `BinaryError::UrlRefused` | URL refused by outbound security policy | core/crates/engine/src/binary_manager.rs:150 | gguf:setup-engine NotReady.error (ipc/gguf.rs; no renderer display tra | unknown | occasional | b | address-blocked |
| `DownloadError::RedirectRefused` | Redirect URL refused by security policy | core/crates/models/src/download.rs:313 | ipc/gguf.rs:439 -> llama.ts:776 (raw) | app | occasional | b | address-blocked |
| `DownloadError::Refused` | URL refused by outbound security policy | core/crates/models/src/download.rs:309 | ipc/gguf.rs:439 -> llama.ts:776 (raw) | app | occasional | b | address-blocked |
| `CacheError::BadRedirect` | Redirect target is not a URL | core/crates/models/src/model_cache.rs:79 | draggy_scheme.rs (outside slice) | app | occasional | b | download-failed |
| `CacheError::Io` | {io} (transparent) | core/crates/models/src/model_cache.rs:75 | draggy_scheme.rs (outside slice) | app | occasional | b | download-failed |
| `CacheError::TooManyRedirects` | Too many redirects | core/crates/models/src/model_cache.rs:77 | only via draggy_scheme.rs (outside slice): HTTP 502 Download failed /  | app | occasional | b | download-failed |
| `CacheError::Transport` | {transport} (transparent) | core/crates/models/src/model_cache.rs:73 | draggy_scheme.rs (outside slice): 502 Upstream unreachable | app | occasional | b | download-failed |
| `DownloadError::Io` | {io text} (passthrough) | core/crates/models/src/download.rs:327 | ipc/gguf.rs:439 -> llama.ts:776 (raw) | app | occasional | b | download-failed |
| `DownloadError::Network` | {reqwest text} (passthrough) | core/crates/models/src/download.rs:319 | ipc/gguf.rs:439 -> llama.ts:776 (raw) | app | common | b | download-failed |
| `DownloadError::Short` | Received {completed} of {total} bytes | core/crates/models/src/download.rs:321 | ipc/gguf.rs:439 -> llama.ts:776 (raw) | app | occasional | b | download-failed |
| `DownloadError::Stalled` | The download stalled: no data for {seconds} seconds | core/crates/models/src/download.rs:317 | ipc/gguf.rs:439 -> llama.ts:776 (raw) | app | occasional | b | download-failed |
| `DownloadError::Status` | Server returned HTTP {status} | core/crates/models/src/download.rs:315 | ipc/gguf.rs:439 -> llama.ts:776 (raw) | app | common | b | download-failed |
| `DownloadError::TooLarge` | The file is larger than the server said | core/crates/models/src/download.rs:323 | ipc/gguf.rs:439 -> llama.ts:776 (raw) | app | occasional | b | download-failed |
| `DownloadError::TooManyRedirects` | Too many redirects | core/crates/models/src/download.rs:311 | ipc/gguf.rs:439 -> llama.ts:776 (raw) | app | occasional | b | download-failed |
| `ipc:gguf:download#error` | {error} (DownloadError Display, rejected IPC) | app/src-tauri/src/ipc/gguf.rs:439 | app/src/llama.ts:776-790 (rejects; raw text) | app | occasional | b | download-failed |
| `ipc:model-size#unavailable` | Size lookup unavailable | app/src-tauri/src/ipc/models.rs:178 | app/src/settings/ModelSearch.tsx:125 (caller; result handling not trac | app | occasional | b | download-failed |
| `BinaryError::Incomplete` | Engine files are incomplete | core/crates/engine/src/binary_manager.rs:156 (raised :1171) | setup result (unknown consumer) | unknown | occasional | b | engine-install-failed |
| `BinaryError::Io` | {io} (transparent) | core/crates/engine/src/binary_manager.rs:166 | setup result / log | unknown | occasional | b | engine-install-failed |
| `BinaryError::NoRelease` | No llama.cpp release matches this platform | core/crates/engine/src/binary_manager.rs:154 | setup result (unknown consumer) | unknown | occasional | b | engine-install-failed |
| `BinaryError::Parse` | could not read the release list: {error} | core/crates/engine/src/binary_manager.rs:164 | setup result / log | unknown | occasional | b | engine-install-failed |
| `BinaryError::Transfer` | {text} (passthrough) | core/crates/engine/src/binary_manager.rs:162 | setup result (unknown consumer); colibri install error text too | unknown | occasional | b | engine-install-failed |
| `binary:unpack-failed` | could not unpack the engine archive | core/crates/engine/src/binary_manager.rs:233 | setup result | unknown | occasional | b | engine-install-failed |
| `colibri:install#windows-only` | The colibri engine is only available on Windows for now. | app/src-tauri/src/ipc/colibri.rs:28 | colibri install result; consumer not traced | app | occasional | b | engine-install-failed |
| `ipc:gguf:setup-engine#not-ready` | NotReady: BinaryError text (passthrough, see BinaryError rows) | app/src-tauri/src/ipc/gguf.rs:238 (error field, no kind) | same consumers as above | unknown | occasional | b | engine-install-failed |
| `code:E_VIDEO_TOO_LARGE` | The video is larger than 4GB. | app/src-tauri/src/ipc/video.rs:401, 426 | app/src/chat/useChatSession.ts:378 via videoErrorKey (app/src/chat/vid | app | occasional | b | file-too-large |
| `code:E_VIDEO_TOO_LONG` | E_VIDEO_TOO_LONG: the video lasts {s}s, over the 4 hour limit | core/crates/media/src/lib.rs:63 | app/src/chat/videoRef.ts:57; map: videoRef.ts only | app | occasional | b | file-too-large |
| `GgufError::BadMagic` | not a gguf file | core/crates/models/src/gguf.rs:43 | swallowed (.ok()) at image_models.rs:241, llama_process.rs:326 | unknown | occasional | b | file-unreadable |
| `GgufError::Io` | read failed | core/crates/models/src/gguf.rs:47 | swallowed (.ok()) | unknown | occasional | b | file-unreadable |
| `GgufError::TooShort` | shorter than a gguf header | core/crates/models/src/gguf.rs:41 | swallowed: .ok() at app/src-tauri/src/engines/image_models.rs:241 and  | unknown | occasional | b | file-unreadable |
| `GgufError::UnsupportedVersion` | unsupported gguf version {n} | core/crates/models/src/gguf.rs:45 | swallowed (.ok()) | unknown | occasional | b | file-unreadable |
| `code:E_ENGINE_MISSING` | The image engine is not installed | app/src-tauri/src/ipc/sd.rs:571; app/src/images/imageJob.ts:10 (render | app/src/tools/image.ts:126 (imageFailure); map: IMAGE_ERRORS | app | occasional | b | image-setup-missing |
| `code:E_MODEL_MISSING` | The image model is not downloaded | app/src-tauri/src/ipc/sd.rs:558 (also :961 map_err message) | app/src/tools/image.ts:126; map: IMAGE_ERRORS | app | occasional | b | image-setup-missing |
| `embed:failed-no-answer` | Embedding failed: the server did not answer | app/src-tauri/src/engines/embed_server.rs:212 | embedding caller not traced | unknown | occasional | b | library-indexing-failed |
| `embed:failed-no-body` | Embedding failed: no body | app/src-tauri/src/engines/embed_server.rs:217 | embedding caller not traced | unknown | occasional | b | library-indexing-failed |
| `embed:failed-status` | Embedding failed ({status}): {detail} | app/src-tauri/src/engines/embed_server.rs:220 | embedding caller not traced | unknown | occasional | b | library-indexing-failed |
| `embed:no-engine` | The AI engine is not installed yet. | app/src-tauri/src/engines/embed_server.rs:25 | unknown (embedding caller not traced) | unknown | occasional | b | library-indexing-failed |
| `ipc:largemodel:plan#hf-http` | Hugging Face returned HTTP {status} | app/src-tauri/src/models/large_store.rs:138 | ipc/models.rs:69 (no consumer) | unknown | occasional | b | model-not-found |
| `ipc:largemodel:plan#hf-unreadable` | Hugging Face sent an unreadable list | app/src-tauri/src/models/large_store.rs:145 | ipc/models.rs:69 (no consumer) | unknown | occasional | b | model-not-found |
| `ipc:largemodel:plan#invalid-repo` | Invalid repository id | app/src-tauri/src/models/large_store.rs:122 | ipc/models.rs:69 -> largeModel (no renderer consumer found) | unknown | occasional | b | model-not-found |
| `colibri:install#network` | The network is not available | app/src-tauri/src/ipc/colibri.rs:34 | colibri install result; consumer not traced | app | occasional | b | offline |
| `ipc:gguf:download#network` | network unavailable | app/src-tauri/src/ipc/gguf.rs:416 (IpcError::Fail) | app/src/llama.ts:776 (rejection propagates) | app | occasional | b | offline |
| `ipc:gguf:setup-engine#network` | network unavailable | app/src-tauri/src/ipc/gguf.rs:206 | setup result ignored at app/src/boot/bootSequence.ts:70 and app/src/on | unknown | occasional | b | offline |
| `ipc:sd:setup-engine#network` | The network is not available | app/src-tauri/src/ipc/sd.rs:472 (same text ipc/colibri.rs:34) | setup result ignored by renderer (app/src/images/useImageEngine.ts:47) | unknown | occasional | b | offline |
| `code:E_CLOUD` | cloud code passed through as message (no-key, http, transport, malformed, not-image) | app/src-tauri/src/ipc/sd.rs:813 | app/src/tools/image.ts:126 (shows raw code as reason); map: none | app | occasional | b | provider-no-key |
| `code:no-key` | provider has no stored key (image cloud, or TTS cloud) | app/src-tauri/src/images/cloud/mod.rs:71 (MissingKey, also :93); app/s | image: ipc/sd.rs:813 -> image.ts:126 raw; tts: app/src/voice/cloudVoic | app | occasional | b | provider-no-key |
| `code:E_FAILED` | {engine error message} or Generation failed (passthrough); also {io error} and {thrown error} | app/src-tauri/src/engines/sd_server.rs:382 (engine_error); app/src-tau | app/src/tools/image.ts:126 (imageFailure falls back to imageErrorFaile | app | occasional | b | unexpected-error |
| `code:E_SAVE` | {message} or The image could not be saved | app/src-tauri/src/ipc/sd.rs:886 | app/src/tools/image.ts:126; map: none | app | occasional | b | unexpected-error |
| `code:E_CANCELLED (video)` | E_CANCELLED: indexing was cancelled | core/crates/media/src/lib.rs:67 | raw via ipc/video.rs:185 | app | occasional | b | video-failed |
| `code:E_FFMPEG_FAILED` | E_FFMPEG_FAILED: ffmpeg exited with {code}: {stderr} | core/crates/media/src/lib.rs:65 (Failed) | raw via ipc/video.rs:185 | app | occasional | b | video-failed |
| `code:E_FFMPEG_MISSING` | E_FFMPEG_MISSING: ffmpeg was not found | core/crates/media/src/lib.rs:61 (MediaError::FfmpegMissing, text lib.r | app/src/chat/videoRef.ts:53 via useChatSession.ts:378; map: videoRef.t | app | occasional | b | video-failed |
| `code:E_IMPORT` | {error} passthrough | app/src-tauri/src/ipc/video.rs:410, 442 | raw text | app | occasional | b | video-failed |
| `code:E_INDEX` | renderer fallback code when video status has no code | app/src/chat/videoStatus.ts:41 | app/src/chat/videoStatus.ts:38 (publish status failed) | app | occasional | b | video-failed |
| `code:E_IO` | E_IO: {error} | core/crates/media/src/lib.rs:69 (Io) | raw via ipc/video.rs:185 | app | occasional | b | video-failed |
| `code:E_NO_FRAME` | E_NO_FRAME: no frame at that time | core/crates/media/src/lib.rs:66 | raw via ipc/video.rs:185 | app | occasional | b | video-failed |
| `code:E_NO_VIDEO_STREAM` | E_NO_VIDEO_STREAM: the file has no video stream | core/crates/media/src/lib.rs:62 | app/src/chat/videoRef.ts:55; map: videoRef.ts only | app | occasional | b | video-failed |
| `code:E_PROBE` | E_PROBE: could not read the video details: {error} | core/crates/media/src/lib.rs:64 (Probe) | raw via ipc/video.rs:185 | app | occasional | b | video-failed |
| `code:E_TIMEOUT` | E_TIMEOUT: ffmpeg took too long | core/crates/media/src/lib.rs:68 | raw via ipc/video.rs:185 | app | occasional | b | video-failed |
| `code:E_VIDEO_MISSING` | The video file is no longer stored. | app/src-tauri/src/ipc/video.rs:253 | useChatSession.ts:378 (raw text) | app | occasional | b | video-failed |
| `code:E_BUSY` | The image engine queue is full | app/src-tauri/src/engines/sd_server.rs:274 (HTTP 429) | app/src/tools/image.ts:126 (imageFailure); map: IMAGE_ERRORS | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `code:E_EXISTS` | {name} already exists | app/src-tauri/src/ipc/sd.rs:525 | app/src/tools/image.ts:154 (model text) and :126 (app card); map: IMAG | app+model | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `code:E_INDEX_NOT_READY` | The video index is not ready. | app/src-tauri/src/ipc/video.rs:610 | raw text | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `code:E_INIT_IMAGE` | {message} from starting-image read (passthrough) | app/src-tauri/src/ipc/sd.rs:608, 619 | app/src/tools/image.ts:126; map: IMAGE_ERRORS | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `code:E_LORA` | There is no LoRA called {name} | app/src-tauri/src/ipc/sd.rs:586 | app/src/tools/image.ts:126; map: IMAGE_ERRORS | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `code:E_PATH` | {message} from path check | app/src-tauri/src/ipc/sd.rs:518 | app/src/tools/image.ts:126; map: IMAGE_ERRORS | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `code:E_PROMPT` | An image needs a description | app/src-tauri/src/engines/sd.rs:232 | app/src/tools/image.ts:126 (imageFailure fallback); map: none | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `code:E_REQUEST` | refusal text, e.g. The description is longer than {MAX} characters / Not a LoRA name: {name} / An image can only be saved as .png, .jpg or . | app/src-tauri/src/engines/sd.rs:405 (refuse); app/src-tauri/src/ipc/sd | app/src/tools/image.ts:126 (imageFailure fallback); map: none | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `code:empty-request` | empty prompt or model | app/src-tauri/src/ipc/images.rs:60 | images:cloud-generate has no renderer consumer (cloudGenerate not call | unknown | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `code:no-consent` | cloud voice used before consent | app/src-tauri/src/ipc/tts.rs:136 | app/src/voice/cloudVoice.ts:110 -> conversation.ts:697 (fallback code) | app | occasional | b-x | input check or stop notice that names its own fix, for the p |
| `code:E_CANCELLED` | Cancelled | app/src-tauri/src/engines/sd_server.rs:368; app/src/images/imageJob.ts | app/src/tools/image.ts:153 (model text: stopped by user); not shown as | model | occasional | c |  |
| `BinaryError::Checksum` | Checksum mismatch for {name} | core/crates/engine/src/binary_manager.rs:152 (raised :1066) | setup result / engine_updater logs | log+unknown | occasional | d | log only, never shown |
| `BinaryError::DoesNotStart` | {tag} does not start on this machine | core/crates/engine/src/binary_manager.rs:160 (raised engine_updater.rs | log only: engine_updater.rs:316 | log | occasional | d | log only, never shown |
| `BinaryError::NoGpuBackend` | {tag} has no GPU backend for this machine | core/crates/engine/src/binary_manager.rs:158 (raised engine_updater.rs | log only: engine_updater.rs:316 'engine update skipped' | log | occasional | d | log only, never shown |
| `DownloadError::Cancelled` | Download cancelled | core/crates/models/src/download.rs:325 | ipc/gguf.rs:438 returns {cancelled:true}; text never shown | none | occasional | d | log only, never shown |
| `HubError::Json` | unreadable answer: {error} | core/crates/models/src/huggingface.rs:760 | hub callers return Option; not traced | log | occasional | d | log only, never shown |
| `HubError::Status` | HTTP {status} | core/crates/models/src/huggingface.rs:758 | hub callers return Option; not traced | log | occasional | d | log only, never shown |
| `HubError::Transport` | {transport} (transparent) | core/crates/models/src/huggingface.rs:756 | hub callers return Option/list; not traced to renderer | log | occasional | d | log only, never shown |
| `cause:corrupt-gguf` | (log cause) not a gguf / invalid magic / truncated | core/crates/engine/src/failure.rs:32 | log-only | log | occasional | d | log only, never shown |
| `cause:gpu-init` | (log cause) CUDA/Vulkan init errors | core/crates/engine/src/failure.rs:36 | log-only | log | occasional | d | log only, never shown |
| `cause:missing-shard` | (log cause) split/shard missing or GGUF -00001-of- open failure | core/crates/engine/src/failure.rs:24 | log-only | log | occasional | d | log only, never shown |
| `cause:out-of-ram` | (log cause) unable to allocate / std::bad_alloc / not enough memory | core/crates/engine/src/failure.rs:17 | log-only | log | occasional | d | log only, never shown |
| `cause:out-of-vram` | (log cause) out of memory / cudaMalloc failed / failed to allocate on gpu | core/crates/engine/src/failure.rs:13 | log-only (llama_process.rs:989, 1168 tracing 'cause') | log | occasional | d | log only, never shown |
| `cause:port-in-use` | (log cause) address already in use | core/crates/engine/src/failure.rs:21 | log-only | log | occasional | d | log only, never shown |
| `cause:unknown` | (log cause) nothing matched | core/crates/engine/src/failure.rs:56 | log-only | log | common | d | log only, never shown |
| `cause:unsupported-architecture` | (log cause) unknown model architecture | core/crates/engine/src/failure.rs:28 | log-only | log | occasional | d | log only, never shown |
| `code:E_LOAD_TIMEOUT` | (no emitter in repo) | none | none | none | internal | d | log only, never shown |
| `code:E_PENDING` | (internal status while indexing) | app/src-tauri/src/ipc/video.rs:467, 757 | video status poll only; not shown | none | internal | d | log only, never shown |
| `code:cancelled` | TTS synthesis cancelled (not an error to the user) | app/src-tauri/src/ipc/tts.rs:186 | cloudVoice.ts:110 skips it | none | occasional | d | log only, never shown |
| `engine.update#rolled-back` | engine failed its first load, rolled back (log text) | core/crates/engine/src/engine_updater.rs:580 | log-only | log | occasional | d | log only, never shown |
| `ipc:search-models#error` | {hub error} (returns success:false) | app/src-tauri/src/ipc/models.rs:160 | app/src/settings/ModelSearch.tsx:96-103 shows no results, logs only | log | occasional | d | log only, never shown |
| `kind:download-failed` | image engine download, extract or rename error text (passthrough), or The image engine archive has no sd-server | app/src-tauri/src/engines/sd_install.rs:436, 441 | log-only (ipc/sd.rs:492); renderer ignores setup result; map: IMAGE_ER | log | occasional | d | log only, never shown |
| `kind:failed` | The image engine would not run (failed) | app/src-tauri/src/engines/sd_install.rs:180 | log-only; map: none | log | occasional | d | log only, never shown |
| `kind:missing-binary` | The image engine would not run (missing-binary) | app/src-tauri/src/engines/sd_install.rs:179 | log-only; map: none | log | occasional | d | log only, never shown |
| `kind:missing-library` | The image engine would not run (missing-library) | app/src-tauri/src/engines/sd_install.rs:452 (smoke_kind:177) | log-only (ipc/sd.rs:492); map: IMAGE_ERRORS | log | occasional | d | log only, never shown |
| `kind:nomem (gateway)` | LOAD_FAIL kind=nomem from colibri gateway stdout | core/crates/engine/src/colibri_runtime.rs:113-126 (parse); colibri.rs: | colibri-nomem reaches renderer (BY_KIND); gateway token itself does no | log | occasional | d | log only, never shown |
| `kind:timeout` | The image engine would not run (timeout) | app/src-tauri/src/engines/sd_install.rs:176 | log-only; map: none | log | occasional | d | log only, never shown |
| `kind:unsupported-cpu` | The image engine would not run (unsupported-cpu) | app/src-tauri/src/engines/sd_install.rs:452 (smoke_kind:178) | log-only; map: IMAGE_ERRORS | log | occasional | d | log only, never shown |
| `kind:unsupported-platform` | No image engine is published for this system | app/src-tauri/src/engines/sd_install.rs:270, 367 | log-only (app/src-tauri/src/ipc/sd.rs:492 warn); renderer ignores sd:s | log | occasional | d | log only, never shown |
| `code:dense-part-too-large` | refusal reason: always-active part plus context does not fit in RAM and VRAM | app/src-tauri/src/engines/tier_planner.rs:160 | tier:plan refusal (no consumer found) | unknown | occasional | d | no caller in the app shows it, or it is never raised |
| `code:no-space` | refusal reason: no internal drive has {n} GB free | app/src-tauri/src/models/large_store.rs:214 (and engines/tier_planner. | ipc/models.rs:~105 (no consumer); tier planner refusal not traced to r | unknown | occasional | d | no caller in the app shows it, or it is never raised |
| `code:ram-floor` | refusal reason from tier planner: not enough RAM for this model | app/src-tauri/src/engines/tier_planner.rs:157 | tier:plan refusal (no app/src consumer for refusal.reason found) | unknown | occasional | d | no caller in the app shows it, or it is never raised |
| `code:usb-drive` | refusal reason: USB drives disconnect under sustained reads. Put the model on an internal NVMe drive. | app/src-tauri/src/models/large_store.rs:205 (and engines/tier_planner. | ipc/models.rs:~105 (largemodel:download {ok:false, error:reason}); no  | unknown | occasional | d | no caller in the app shows it, or it is never raised |
| `hardware:bench#busy` | busy | core/crates/engine/src/hardware_probe.rs:734, 749 | app/src-tauri/src/ipc/hardware.rs:73 (error field); consumer not trace | unknown | occasional | d | no caller in the app shows it, or it is never raised |
| `hardware:bench#cancelled` | cancelled | core/crates/engine/src/hardware_probe.rs:464 (BenchError::Cancelled) | ipc/hardware.rs:74 (raw cancelled) | unknown | occasional | d | no caller in the app shows it, or it is never raised |
| `hardware:bench#no-space` | no-space | core/crates/engine/src/hardware_probe.rs:745 | ipc/hardware.rs:73; consumer not traced | unknown | occasional | d | no caller in the app shows it, or it is never raised |
| `hardware:bench#unknown-volume` | unknown-volume | core/crates/engine/src/hardware_probe.rs:741 | ipc/hardware.rs:73; consumer not traced | unknown | occasional | d | no caller in the app shows it, or it is never raised |
| `ipc:chat-gateway#too-large` | The request body is too large. (HTTP 413) | app/src-tauri/src/chat_gateway.rs:228 | external HTTP client | unknown | occasional | d | no caller in the app shows it, or it is never raised |
| `ipc:chat-gateway#unauthorized` | Missing or wrong gateway token. (HTTP 401, kind provider-unknown-error) | app/src-tauri/src/chat_gateway.rs:221 | external HTTP client only; never reaches the renderer | unknown | occasional | d | no caller in the app shows it, or it is never raised |
| `ipc:chat-gateway#unreachable` | The gateway could not reach the provider. (HTTP 502) | app/src-tauri/src/chat_gateway.rs:262 | external HTTP client | unknown | occasional | d | no caller in the app shows it, or it is never raised |
| `ipc:largemodel:download#busy` | busy | app/src-tauri/src/ipc/models.rs:87 | no renderer consumer | unknown | occasional | d | no caller in the app shows it, or it is never raised |
| `ipc:largemodel:download#cancelled` | cancelled | app/src-tauri/src/models/large_store.rs:600, 803 | no renderer consumer | unknown | occasional | d | no caller in the app shows it, or it is never raised |
| `ipc:largemodel:download#checksum` | Checksum mismatch for {path} | app/src-tauri/src/models/large_store.rs:675 | no renderer consumer | unknown | occasional | d | no caller in the app shows it, or it is never raised |
| `ipc:largemodel:download#http` | Server returned HTTP {status} | app/src-tauri/src/models/large_store.rs:564 | no renderer consumer | unknown | occasional | d | no caller in the app shows it, or it is never raised |
| `ipc:largemodel:download#incomplete` | {path}: incomplete download | app/src-tauri/src/models/large_store.rs:660 | no renderer consumer | unknown | occasional | d | no caller in the app shows it, or it is never raised |
| `ipc:largemodel:download#redirects` | Too many redirects / Unsupported redirect | app/src-tauri/src/models/large_store.rs:557, 560, 568 | no renderer consumer | unknown | occasional | d | no caller in the app shows it, or it is never raised |
| `ipc:largemodel:download#url-refused` | URL refused by outbound security policy | app/src-tauri/src/models/large_store.rs:543 | no renderer consumer | unknown | occasional | d | no caller in the app shows it, or it is never raised |
| `kind:account-access-denied` | (no translation key) | core/crates/providers/src/types.rs:277 (serde name; no constructor fou | none: no BY_KIND entry, no translation | unknown | occasional | d | no caller in the app shows it, or it is never raised |
| `warning:unknown-drive` | tier planner warning for a drive of unknown role | app/src-tauri/src/engines/tier_planner.rs:228 | tier:plan warnings (no consumer found) | unknown | occasional | d | no caller in the app shows it, or it is never raised |
| `EngineHost::Launch` | {text} (passthrough; MLX text below) | core/crates/engine/src/engine_host.rs:39 | none (dead) | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `EngineHost::UnknownEngine` | Unknown engine: {kind} | core/crates/engine/src/engine_host.rs:37 (raised :112) | none: EngineHost has no caller outside the crate | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `code:E_BAD_ARGS` | A video hash is required. / A file path is required. / No video data. / At least one time is required. | app/src-tauri/src/ipc/video.rs:294, 376, 422, 484, 565, 589, 603, 648, | raw text | app | internal | d | should not happen; the generic entry covers it if it does |
| `code:E_STORAGE` | {error} passthrough (storage error) | app/src-tauri/src/ipc/video.rs:256 | raw text | app | internal | d | should not happen; the generic entry covers it if it does |
| `code:E_STORAGE_CLOSED` | The chat database is not open. | app/src-tauri/src/ipc/video.rs:246 | video renderer shows reply.error (useChatSession.ts:378 fallback) | app | internal | d | should not happen; the generic entry covers it if it does |
| `code:closed` | TTS store closed while saving consent | app/src-tauri/src/ipc/tts.rs:103, 116 | app/src/voice (consent write; result not traced) | app | internal | d | should not happen; the generic entry covers it if it does |
| `code:unknown-provider` | unknown provider id (image and TTS channels both use it) | app/src-tauri/src/ipc/images.rs:54, 58; app/src-tauri/src/ipc/tts.rs:9 | image: ipc/sd.rs:813 -> image.ts; tts: cloudVoice.ts:110 | app | internal | d | should not happen; the generic entry covers it if it does |
| `embed:unexpected-shape` | Embedding model returned an unexpected shape | app/src-tauri/src/engines/embed_server.rs:26 | embedding caller not traced | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `ipc:chat-gateway#csp` | the CSP is not a policy string | app/src-tauri/src/chat_gateway.rs:403 | unknown (Err returned to caller) | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `ipc:largemodel:download#task-join` | {join error} passthrough | app/src-tauri/src/models/large_store.rs:786 | no renderer consumer | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `kind:mlx-nomem` | MLX start: out of memory / insufficient memory | core/crates/engine/src/mlx_runtime.rs:96 (failure_key) | none: mlx_runtime start has no caller outside its crate (dead) | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `kind:mlx-port-busy` | MLX start: address already in use | core/crates/engine/src/mlx_runtime.rs:100 | none (dead, no caller) | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `kind:mlx-runtime-missing` | MLX start: no module named mlx | core/crates/engine/src/mlx_runtime.rs:98 | none (dead, no caller) | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `kind:mlx-start-failed` | MLX start failed (fallback key) | core/crates/engine/src/mlx_runtime.rs:106 | none (dead, no caller) | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `kind:mlx-unsupported-model` | MLX start: unsupported model / model type not supported | core/crates/engine/src/mlx_runtime.rs:104 | none (dead, no caller) | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `mlx:requirement-empty` | no requirements | core/crates/engine/src/mlx_runtime.rs:81 | none (dead) | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `mlx:requirement-hash` | {name}: missing or malformed sha256 hash | core/crates/engine/src/mlx_runtime.rs:72 | none (dead) | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `mlx:requirement-not-pinned` | {spec}: not pinned with == | core/crates/engine/src/mlx_runtime.rs:61 | none (dead) | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `mlx:unavailable` | The MLX engine runs only on Apple silicon Macs. | core/crates/engine/src/engine_host.rs:51; core/crates/engine/src/mlx_r | none (dead) | unknown | internal | d | should not happen; the generic entry covers it if it does |

### Sandbox, launcher, installer

| Key | English text or pattern | Raised at | Shown at | Sees it | Freq | Group | Entry |
|---|---|---|---|---|---|---|---|
| `setup:fetch_checked#sha256` | {file} does not match its pinned SHA-256, so it was deleted. | core/crates/tools/src/vm/setup.rs:154 | app/src/chat/SandboxNotice.tsx:84 | app | occasional | b | download-damaged |
| `ipc:sandbox.install#download` | {url}: {error} | app/src-tauri/src/terminals/vm.rs:94 | app/src/chat/SandboxNotice.tsx:84 | app | occasional | b | download-failed |
| `sandboxGitChanged` | A command in the sandbox changed the config, hooks or attributes of the git repository {path}. Git run there could run what it holds. | app/src/translations.ts:1252 | app/src/chat/SandboxNotice.tsx:43 | app | occasional | b | git-turned-off |
| `sandboxGitMore` | Other git repositories a sandbox command made or changed: {count}. | app/src/translations.ts:1255 | app/src/chat/SandboxNotice.tsx:46 | app | occasional | b | git-turned-off |
| `sandboxGitOffUnpinned` | Draggy's git stays off for this project because of {path}. Remove that repository to turn it back on. | app/src/translations.ts:1253 | app/src/chat/SandboxNotice.tsx:23 | app | occasional | b | git-turned-off |
| `sandboxGitOffUnreadable` | Draggy's git stays off: {file} could not be read ({error}). Remove that file to turn git back on. | app/src/translations.ts:1254 | app/src/chat/SandboxNotice.tsx:25 | app | occasional | b | git-turned-off |
| `sandboxGitPlanted` | A command in the sandbox made the git repository {path}. Draggy left it in place. Git run there could run what it holds. | app/src/translations.ts:1251 | app/src/chat/SandboxNotice.tsx:38 | app | occasional | b | git-turned-off |
| `vm:Boot#bare-git` | {project} is a bare git repository, so the sandbox cannot share it read-only | core/crates/tools/src/vm/git_guard.rs:37 | app/src/chat/SandboxNotice.tsx:60 | app | occasional | b | git-turned-off |
| `vm:Boot#git-refused` | {dot_git} {why}, so the sandbox cannot share it read-only | core/crates/tools/src/vm/git_guard.rs:44 | app/src/chat/SandboxNotice.tsx:60 | app | occasional | b | git-turned-off |
| `launcher:core-exited` | sandbox: core exited before the VM started | app/sandbox/src/krun.rs:128 | app/src/chat/SandboxNotice.tsx:60 (VM exit tail) | app | occasional | b | sandbox-did-not-start |
| `launcher:krun-call-failed` | sandbox: {name} failed: {code} | app/sandbox/src/krun.rs:94 | app/src/chat/SandboxNotice.tsx:60 (VM exit tail) | app | occasional | b | sandbox-did-not-start |
| `launcher:krun-dlerror` | sandbox: {dlerror text} | app/sandbox/src/krun.rs:54 | app/src/chat/SandboxNotice.tsx:60 (VM exit tail) | app | occasional | b | sandbox-did-not-start |
| `proxy:idle-timeout` | no bytes moved for the idle timeout | core/crates/tools/src/vm/proxy.rs:143 | unknown | unknown | occasional | b | sandbox-did-not-start |
| `vm:Agent#wslc-not-in-time` | the guest agent is unreachable: it did not start in time | core/crates/tools/src/vm/wslc.rs:269 | unknown | terminal | occasional | b | sandbox-did-not-start |
| `vm:Boot#agent-no-answer` | the guest agent did not answer | core/crates/tools/src/vm/krun.rs:149 | app/src/chat/SandboxNotice.tsx:60 | app | occasional | b | sandbox-did-not-start |
| `vm:Boot#io-krun` | {passthrough: io error} | core/crates/tools/src/vm/krun.rs:74 | app/src/chat/SandboxNotice.tsx:60 | app | occasional | b | sandbox-did-not-start |
| `vm:Boot#io-linux` | {passthrough: io error} | core/crates/tools/src/vm/linux.rs:249 | app/src/chat/SandboxNotice.tsx:60 | app | occasional | b | sandbox-did-not-start |
| `vm:Boot#network-relay` | the network relay: {error} | core/crates/tools/src/vm/wslc.rs:128 | unknown | terminal | occasional | b | sandbox-did-not-start |
| `vm:Boot#vm-exited` | the VM exited with {status}: {launcher stderr tail} | core/crates/tools/src/vm/krun.rs:139 | app/src/chat/SandboxNotice.tsx:60 | app | occasional | b | sandbox-did-not-start |
| `vm:Boot#wslc-stderr` | {passthrough: wslc stderr} or 'wslc failed without a message' | core/crates/tools/src/vm/wslc.rs:115 | unknown | terminal | occasional | b | sandbox-did-not-start |
| `windows:run#spawn` | {program}: {error} | core/crates/tools/src/vm/windows.rs:353 | core/crates/cli/src/sandbox.rs:236 | terminal | occasional | b | sandbox-did-not-start |
| `windows:run#timeout` | {program} did not answer in {secs} s | core/crates/tools/src/vm/windows.rs:354 | core/crates/cli/src/sandbox.rs:236 | terminal | occasional | b | sandbox-did-not-start |
| `container:grant-no-admin-read-marker` | sandbox: needs-admin-read: {folder} | app/sandbox/src/container.rs:176 | app/src-tauri/src/terminals/sandbox.rs:522 (admin prompt) | app | occasional | b | sandbox-folder-access |
| `container:list-no-cap` | sandbox: no list capability (error {code}) | app/sandbox/src/container.rs:98 | unknown | unknown | occasional | b | sandbox-folder-access |
| `container:list-open` | sandbox: cannot open {folder} to containers (error {error}) | app/sandbox/src/container.rs:115 | unknown | unknown | occasional | b | sandbox-folder-access |
| `container:needs-admin-marker` | sandbox: needs-admin: {parent} | app/sandbox/src/container.rs:85 | app/src-tauri/src/terminals/sandbox.rs:522 (admin prompt) | app | occasional | b | sandbox-folder-access |
| `sandboxUnavailableKvmDenied` | your user cannot open /dev/kvm. Add yourself to the kvm group, then sign in again. | core/crates/tools/src/vm/linux.rs:93 | app/src/chat/SandboxNotice.tsx:67 | app | occasional | b | sandbox-kvm-permission |
| `setup:Status::Failed` | WSL failed: {error} | core/crates/tools/src/vm/windows.rs:189 | core/crates/cli/src/sandbox.rs:126 | terminal | occasional | b | sandbox-needs-wsl |
| `setup:Unavailable::NoWsl` | WSL is not installed | core/crates/tools/src/vm/windows.rs:141 | core/crates/cli/src/sandbox.rs:150 | terminal | occasional | b | sandbox-needs-wsl |
| `setup:Unavailable::RestartPending` | WSL works once Windows restarts; restart, then run `draggy sandbox install` again | core/crates/tools/src/vm/windows.rs:181 | core/crates/cli/src/sandbox.rs:156 | terminal | occasional | b | sandbox-needs-wsl |
| `setup:Unavailable::WslOld` | WSL is too old for containers | core/crates/tools/src/vm/windows.rs:139 | core/crates/cli/src/sandbox.rs:151 | terminal | occasional | b | sandbox-needs-wsl |
| `windows:install#declined` | Windows did not get administrator rights, so WSL was not installed. | core/crates/tools/src/vm/windows.rs:382 | core/crates/cli/src/sandbox.rs:236 | terminal | occasional | b | sandbox-needs-wsl |
| `windows:install#failed` | WSL's installer failed: {said} | core/crates/tools/src/vm/windows.rs:384 | core/crates/cli/src/sandbox.rs:236 | terminal | occasional | b | sandbox-needs-wsl |
| `windows:install#import-output` | The image could not be imported: {wslc output} | core/crates/tools/src/vm/windows.rs:262 | core/crates/cli/src/sandbox.rs:236 | terminal | occasional | b | sandbox-needs-wsl |
| `windows:install#no-containers` | WSL's installer finished, but WSL containers are still missing. | core/crates/tools/src/vm/windows.rs:221 | core/crates/cli/src/sandbox.rs:236 | terminal | occasional | b | sandbox-needs-wsl |
| `windows:install#not-installed-yet` | WSL is not installed yet. | core/crates/tools/src/vm/windows.rs:238 | core/crates/cli/src/sandbox.rs:236 | terminal | occasional | b | sandbox-needs-wsl |
| `cli:not-ready` | The CLI runs no commands until the sandbox is set up: {reason}. | core/crates/cli/src/sandbox.rs:219 | core/crates/cli/src/sandbox.rs:232 | terminal | occasional | b | sandbox-not-installed |
| `cli:nothing-installed` | Nothing was installed. | core/crates/cli/src/sandbox.rs:320 | core/crates/cli/src/sandbox.rs:320 | terminal | occasional | b | sandbox-not-installed |
| `linux:install#zstd` | zstd is not installed. | core/crates/tools/src/vm/linux.rs:135 | app/src/chat/SandboxNotice.tsx:84 | app | occasional | b | sandbox-not-installed |
| `sandboxUnavailableNoZstd` | zstd, which unpacks the download, is not installed. Install the zstd package first. | core/crates/tools/src/vm/linux.rs:115 | app/src/chat/SandboxNotice.tsx:67 | app | occasional | b | sandbox-not-installed |
| `cli:install-error` | draggy: {error} | core/crates/cli/src/sandbox.rs:236 | terminal (stderr) | terminal | occasional | b | sandbox-setup-failed |
| `linux:install#rename` | {passthrough: io error} | core/crates/tools/src/vm/linux.rs:158 | app/src/chat/SandboxNotice.tsx:84 | app | occasional | b | sandbox-setup-failed |
| `linux:install#unpack` | The root disk could not be unpacked: {error} | core/crates/tools/src/vm/linux.rs:156 | app/src/chat/SandboxNotice.tsx:84 | app | occasional | b | sandbox-setup-failed |
| `linux:run_tool#exit` | {program} failed: {stderr} | core/crates/tools/src/vm/linux.rs:207 | app/src/chat/SandboxNotice.tsx:84 | app | occasional | b | sandbox-setup-failed |
| `linux:run_tool#spawn` | {program}: {error} | core/crates/tools/src/vm/linux.rs:203 | app/src/chat/SandboxNotice.tsx:84 | app | occasional | b | sandbox-setup-failed |
| `sandboxUnavailableArch` | this processor is not supported. | core/crates/tools/src/vm/linux.rs:78 | app/src/chat/SandboxNotice.tsx:67 | app | occasional | b | sandbox-unsupported-system |
| `sandboxUnavailableNoKvm` | /dev/kvm is missing. Turn on virtualization in the firmware settings. | core/crates/tools/src/vm/linux.rs:83 | app/src/chat/SandboxNotice.tsx:67 | app | occasional | b | sandbox-virtualization-off |
| `setup:Unavailable::NoVirtualization` | WSL cannot start its VM; turn on virtualization in the firmware settings and Virtual Machine Platform in Windows features | core/crates/tools/src/vm/windows.rs:183 | core/crates/cli/src/sandbox.rs:152 | terminal | occasional | b | sandbox-virtualization-off |
| `GitOff::NoRepo` | This folder is not a git repository. | core/crates/tools/src/vm/git_guard.rs:293 | core/crates/tools/src/git.rs:70 | model | occasional | c |  |
| `GitOff::Unpinned` | Draggy's git stays off for this project: {path} is a git repository a sandbox may have made, and none was pinned. | core/crates/tools/src/vm/git_guard.rs:283 | core/crates/tools/src/git.rs:70 | model | occasional | c |  |
| `GitOff::Unreadable` | Draggy's git stays off: {file} could not be read ({error}), so Draggy cannot tell which git folders a sandbox made. | core/crates/tools/src/vm/git_guard.rs:288 | core/crates/tools/src/git.rs:70 | model | occasional | c |  |
| `agent:spawn-error` | sandbox: {os error} | core/crates/tools/src/vm/agent.py:100 | model via guest command stderr | model | occasional | c |  |
| `container:attributes` | sandbox: cannot set the container attributes (error {win32}) | app/sandbox/src/container.rs:263 | model via Tauri stderr capture | model | internal | c |  |
| `container:create-profile` | sandbox: cannot create the container ({hresult}) | app/sandbox/src/container.rs:154 | model via Tauri stderr capture | model | occasional | c |  |
| `container:grant` | sandbox: cannot grant access to {folder} (error {code}) | app/sandbox/src/container.rs:169 | model via Tauri stderr capture | model | occasional | c |  |
| `container:job` | sandbox: cannot bind the command to a job (error {win32}) | app/sandbox/src/container.rs:317 | model via Tauri stderr capture | model | internal | c |  |
| `container:start` | sandbox: cannot start the command (error {failure}) | app/sandbox/src/container.rs:300 | model via Tauri stderr capture | model | occasional | c |  |
| `container:volume` | sandbox: {folder} is not on an NTFS or ReFS volume, so it cannot be isolated | app/sandbox/src/container.rs:132 | model via Tauri stderr capture | model | occasional | c |  |
| `grant:win32-codes` | (no text: returns a Win32 error code only) | app/sandbox/src/grant.rs:159 | model via container.rs:169 / 176 / 178 messages | model | occasional | c |  |
| `launcher:spec-bad` | sandbox: bad spec: {serde error} | app/sandbox/src/spec.rs:29 | model via Tauri stderr capture | model | internal | c |  |
| `launcher:spec-identity` | sandbox: bad identity name | app/sandbox/src/spec.rs:40 | model via Tauri stderr capture | model | internal | c |  |
| `launcher:spec-no-command` | sandbox: the spec has no command | app/sandbox/src/spec.rs:31 | model via Tauri stderr capture | model | internal | c |  |
| `launcher:spec-read` | sandbox: cannot read the spec: {io error} | app/sandbox/src/spec.rs:28 | model via Tauri stderr capture | model | internal | c |  |
| `launcher:usage` | usage: draggy-sandbox [--grant \| --diagnose] <spec.json> | app/sandbox/src/main.rs:44 | model via Tauri stderr capture | model | internal | c |  |
| `launcher:windows-only` | sandbox: this launcher only runs on Windows | app/sandbox/src/main.rs:67 | model via Tauri stderr capture | model | internal | c |  |
| `proxy:400-head-size` | the request head is over 16 KiB | core/crates/tools/src/vm/proxy.rs:352 | model via guest client output | model | internal | c |  |
| `proxy:400-malformed` | malformed {what} | core/crates/tools/src/vm/proxy.rs:380 | model via guest client output | model | occasional | c |  |
| `proxy:400-uri-form` | expected CONNECT or an absolute http:// URI | core/crates/tools/src/vm/proxy.rs:416 | model via guest client output | model | occasional | c |  |
| `proxy:403-dotted-name` | {name} is neither a dotted-quad address nor a host name | core/crates/tools/src/vm/proxy.rs:468 | model via guest client output | model | occasional | c |  |
| `proxy:403-own-address` | {host} is {ip}, this computer's own address | core/crates/tools/src/vm/proxy.rs:273 | model via guest client output | model | internal | c |  |
| `proxy:403-own-network` | {host} is {ip}, this computer's own address or network | core/crates/tools/src/vm/proxy.rs:229 | model via guest client output | model | occasional | c |  |
| `proxy:403-private` | {host} is {ip}, a private or local address | core/crates/tools/src/vm/proxy.rs:223 | model via guest client output | model | occasional | c |  |
| `proxy:408-head` | the request head took too long | core/crates/tools/src/vm/proxy.rs:186 | model via guest client output | model | occasional | c |  |
| `proxy:502-connect` | could not connect to {host} at {ip}: {error} | core/crates/tools/src/vm/proxy.rs:237 | model via guest client output | model | occasional | c |  |
| `proxy:502-hung-up` | {host} hung up | core/crates/tools/src/vm/proxy.rs:269 | model via guest client output | model | occasional | c |  |
| `proxy:502-no-address` | {host} has no address | core/crates/tools/src/vm/proxy.rs:233 | model via guest client output | model | occasional | c |  |
| `proxy:502-resolve` | could not resolve {name}: {error} | core/crates/tools/src/vm/proxy.rs:218 | model via guest client output | model | occasional | c |  |
| `proxy:502-timed-out` | {host} timed out | core/crates/tools/src/vm/proxy.rs:193 | model via guest client output | model | occasional | c |  |
| `sandbox:grant-failed` | The sandbox could not get access to the folder: {launcher stderr} | app/src-tauri/src/terminals/sandbox.rs:571 | app/src-tauri/src/terminals/commands.rs:283 | model | occasional | c |  |
| `shell:ShellError::SandboxUnavailable` | The sandbox is not available, so the command was not run. | core/crates/tools/src/shell.rs:56 | core/crates/tools/src/shell.rs:313 | model | occasional | c |  |
| `shell:ShellError::Vm` | The sandbox VM could not run the command: {error} | core/crates/tools/src/shell.rs:58 | core/crates/tools/src/shell.rs:440 | model | occasional | c |  |
| `terminals/sandbox.rs:UNAVAILABLE (non-windows)` | This system has no sandbox yet, so the command was not run. Ask with request_outside_sandbox to run it with the user's approval. | app/src-tauri/src/terminals/sandbox.rs:25 | app/src-tauri/src/terminals/sandbox.rs:269 | model | internal | c |  |
| `terminals/sandbox.rs:UNAVAILABLE (windows)` | The sandbox is not available, so the command was not run. | app/src-tauri/src/terminals/sandbox.rs:23 | app/src-tauri/src/terminals/sandbox.rs:269 | model | occasional | c |  |
| `terminals/sandbox.rs:cwd-outside` | The command's folder is outside the project. | app/src-tauri/src/terminals/sandbox.rs:280 | app/src-tauri/src/terminals/sandbox.rs:280 | model | occasional | c |  |
| `terminals/sandbox.rs:project-missing` | The project folder is not available. | app/src-tauri/src/terminals/sandbox.rs:273 | app/src-tauri/src/terminals/sandbox.rs:273 | model | occasional | c |  |
| `vm:Agent#connection-refused` | the guest agent is unreachable: connection refused | core/crates/tools/src/vm/pool.rs:277 | core/crates/tools/src/shell.rs:440 | model | occasional | c |  |
| `vm:Agent#frame-too-large` | the guest agent is unreachable: frame too large | core/crates/tools/src/vm/wire.rs:53 | shell.rs:440 | model | internal | c |  |
| `vm:Agent#no-ping-reply` | the guest agent is unreachable: no ping reply | core/crates/tools/src/vm/wire.rs:87 | unknown | model | occasional | c |  |
| `vm:Agent#relay-before-ready` | the guest agent is unreachable: the relay spoke before it was ready | core/crates/tools/src/vm/mux.rs:45 | unknown | model | internal | c |  |
| `vm:Agent#relay-frame-size` | the guest agent is unreachable: the relay sent a frame over the size limit | core/crates/tools/src/vm/mux.rs:239 | unknown | model | internal | c |  |
| `vm:Agent#relay-unknown-frame` | the guest agent is unreachable: the relay sent an unknown frame | core/crates/tools/src/vm/mux.rs:93 | unknown | model | internal | c |  |
| `vm:NOT_READY (Linux)` | The sandbox VM is not set up on this computer, so the command was not run. Ask with request_outside_sandbox to run it. | app/src-tauri/src/terminals/vm.rs:36 | app/src-tauri/src/terminals/vm.rs:134 | model | occasional | c |  |
| `vm:Protocol` | the guest agent broke the protocol: unexpected frame {kind} | core/crates/tools/src/vm/wire.rs:169 | core/crates/tools/src/shell.rs:440 | model | internal | c |  |
| `vm:SandboxError::Agent` | the guest agent is unreachable: {io error} | core/crates/tools/src/vm/mod.rs:126 | core/crates/tools/src/shell.rs:440 | model | occasional | c |  |
| `vm:SandboxError::Cwd` | the working folder must be inside the project: {path} | core/crates/tools/src/vm/mod.rs:121 | core/crates/tools/src/shell.rs:440 | model | occasional | c |  |
| `container:warn-list-grant` | sandbox: warning: cannot let the container list {parent} (error {code}) | app/sandbox/src/container.rs:87 | log | log | occasional | d | log only, never shown |
| `container:warn-no-grant` | sandbox: warning: no access granted to {folder} (error {code}) | app/sandbox/src/container.rs:178 | log | log | occasional | d | log only, never shown |
| `container:warn-no-list-cap` | sandbox: warning: no list capability (error {code}) | app/sandbox/src/container.rs:75 | log | log | occasional | d | log only, never shown |
| `relay.py:bad-frame` | relay: bad frame {kind} | core/crates/tools/src/vm/relay.py:50 | unknown | log | internal | d | log only, never shown |
| `relay.py:frame-too-long` | relay: frame too long | core/crates/tools/src/vm/relay.py:94 | unknown | log | internal | d | log only, never shown |
| `agent:boot-capabilities` | drop capability {n} / clear ambient capabilities: {errno text} | core/crates/tools/src/vm/agent.py:61 | app/src/chat/SandboxNotice.tsx:60 (VM exit tail via krun.rs:139) | app | internal | d | should not happen; the generic entry covers it if it does |
| `agent:boot-mount` | mount {source} on {target}: {errno text} | core/crates/tools/src/vm/agent.py:40 | app/src/chat/SandboxNotice.tsx:60 (VM exit tail via krun.rs:139) | app | internal | d | should not happen; the generic entry covers it if it does |
| `bundle:deb-rpm-appimage` | (no install scripts) | app/src-tauri/tauri.linux.conf.json:7 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `cli:runtime-start` | Could not start the runtime: {error} | core/crates/cli/src/sandbox.rs:207 | core/crates/cli/src/sandbox.rs:236 | terminal | internal | d | should not happen; the generic entry covers it if it does |
| `diagnose:child-cwd` | {"error":"no current directory"} | app/sandbox/src/diagnose.rs:51 | terminal (dev --diagnose, stdout JSON) | terminal | internal | d | should not happen; the generic entry covers it if it does |
| `diagnose:no-launcher` | sandbox: cannot find the launcher | app/sandbox/src/diagnose.rs:31 | terminal (dev --diagnose) | terminal | internal | d | should not happen; the generic entry covers it if it does |
| `ipc:sandbox.install#oversize` | {url}: sent more than the pinned {size} bytes | app/src-tauri/src/terminals/vm.rs:105 | app/src/chat/SandboxNotice.tsx:84 | app | internal | d | should not happen; the generic entry covers it if it does |
| `launcher:cmdline-too-long` | sandbox: the guest command line must be one short line | app/sandbox/src/krun.rs:117 | app/src/chat/SandboxNotice.tsx:60 (VM exit tail) | app | internal | d | should not happen; the generic entry covers it if it does |
| `launcher:krun-no-symbol` | sandbox: libkrun has no {name} | app/sandbox/src/krun.rs:86 | app/src/chat/SandboxNotice.tsx:60 (VM exit tail) | app | internal | d | should not happen; the generic entry covers it if it does |
| `launcher:krun-nul` | sandbox: NUL byte in {text} | app/sandbox/src/krun.rs:77 | app/src/chat/SandboxNotice.tsx:60 (VM exit tail) | app | internal | d | should not happen; the generic entry covers it if it does |
| `launcher:start-returned` | sandbox: krun_start_enter returned | app/sandbox/src/krun.rs:284 | app/src/chat/SandboxNotice.tsx:60 (VM exit tail) | app | internal | d | should not happen; the generic entry covers it if it does |
| `launcher:vm-spec` | sandbox: bad VM spec: {serde error} | app/sandbox/src/main.rs:22 | app/src/chat/SandboxNotice.tsx:60 (VM exit tail via krun.rs:139) | app | internal | d | should not happen; the generic entry covers it if it does |
| `linux:install#arch` | The sandbox does not run on this processor. | core/crates/tools/src/vm/linux.rs:130 | app/src/chat/SandboxNotice.tsx:84 | app | internal | d | should not happen; the generic entry covers it if it does |
| `nsis:hooks.nsi` | (no messages) | app/src-tauri/nsis/hooks.nsi:4 | unknown | unknown | internal | d | should not happen; the generic entry covers it if it does |
| `sandbox-git.json:version` | version {n} is not one Draggy reads | core/crates/tools/src/vm/git_guard.rs:591 | app/src/chat/SandboxNotice.tsx:25 (and git.rs:70) | app | internal | d | should not happen; the generic entry covers it if it does |
| `sandboxUnavailableNoLauncher` | the sandbox launcher is missing from this install. | core/crates/tools/src/vm/linux.rs:98 | app/src/chat/SandboxNotice.tsx:67 | app | internal | d | should not happen; the generic entry covers it if it does |
| `sandboxUnavailableNoLibkrun` | libkrun is missing from this install. | core/crates/tools/src/vm/linux.rs:107 | app/src/chat/SandboxNotice.tsx:67 | app | internal | d | should not happen; the generic entry covers it if it does |
| `vm:Agent#wslc-no-pipe` | the guest agent is unreachable: wslc has no output pipe | core/crates/tools/src/vm/wslc.rs:270 | unknown | terminal | internal | d | should not happen; the generic entry covers it if it does |
| `vm:Agent#wslc-no-pipes` | the guest agent is unreachable: wslc has no output pipes | core/crates/tools/src/vm/wslc.rs:160 | unknown | terminal | internal | d | should not happen; the generic entry covers it if it does |
| `vm:Boot#git-state` | The sandbox cannot start: Draggy has not loaded sandbox-git.json, so it could not tell later which git folders the sandbox made | core/crates/tools/src/vm/git_guard.rs:399 | app/src/chat/SandboxNotice.tsx:60 | app | internal | d | should not happen; the generic entry covers it if it does |
| `vm:Boot#unicode-path` | {path} is not valid Unicode | core/crates/tools/src/vm/wslc.rs:409 | unknown | terminal | internal | d | should not happen; the generic entry covers it if it does |
| `windows:install#cannot-start-here` | The sandbox cannot start here ({reason:?}). | core/crates/tools/src/vm/windows.rs:240 | core/crates/cli/src/sandbox.rs:236 | terminal | internal | d | should not happen; the generic entry covers it if it does |
| `windows:install#import-error` | The image could not be imported: {error} | core/crates/tools/src/vm/windows.rs:263 | core/crates/cli/src/sandbox.rs:236 | terminal | internal | d | should not happen; the generic entry covers it if it does |
| `windows:install#processor` | The sandbox does not run on this processor. | core/crates/tools/src/vm/windows.rs:245 | core/crates/cli/src/sandbox.rs:236 | terminal | internal | d | should not happen; the generic entry covers it if it does |
