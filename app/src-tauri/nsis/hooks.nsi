; Runs before Tauri copies files. Closes a running app and removes the Electron build, leaving %APPDATA%\Draggy alone.
; The Electron installer put its build in LOCALAPPDATA\Programs (per user) or Program Files (per machine).
!macro NSIS_HOOK_PREINSTALL
  nsExec::ExecToLog 'taskkill /F /IM Draggy.exe /T'
  IfFileExists "$LOCALAPPDATA\Programs\Draggy\Uninstall Draggy.exe" 0 +2
  ExecWait '"$LOCALAPPDATA\Programs\Draggy\Uninstall Draggy.exe" /S _?=$LOCALAPPDATA\Programs\Draggy'
  IfFileExists "$PROGRAMFILES64\Draggy\Uninstall Draggy.exe" 0 +2
  ExecWait '"$PROGRAMFILES64\Draggy\Uninstall Draggy.exe" /S _?=$PROGRAMFILES64\Draggy'
!macroend

; Running the installer is the yes for the command sandbox. A first install sets it up now; updates (/UPDATE), silent
; (/S) and passive (/P) installs never wait or ask for administrator rights, so they leave it to the app's next start.
!macro NSIS_HOOK_POSTINSTALL
  ${If} $UpdateMode <> 1
  ${AndIf} $PassiveMode <> 1
  ${AndIfNot} ${Silent}
    !insertmacro DRAGGY_SETUP_SANDBOX "$PROGRAMFILES64\WSL" "$WINDIR\System32" "$APPDATA\Draggy" "$INSTDIR\${MAINBINARYNAME}.exe"
  ${Else}
    !insertmacro DRAGGY_REQUEST_SANDBOX "$APPDATA\Draggy"
  ${EndIf}
!macroend

; The app's marker (vm::windows::Setup): when the app starts it imports the pinned image without asking. Uses $1.
!macro DRAGGY_REQUEST_SANDBOX DATA_DIR
  CreateDirectory "${DATA_DIR}\sandbox\wsl"
  FileOpen $1 "${DATA_DIR}\sandbox\wsl\setup-requested" w
  FileClose $1
!macroend

; With WSL there, the installed app downloads and imports the image as this unelevated user; without it, the WSL step.
; Takes the folders and the app as arguments so a test can stand in for them. Uses $0 and $1.
!macro DRAGGY_SETUP_SANDBOX WSL_DIR SYSTEM_DIR DATA_DIR APP
  ${If} ${FileExists} "${WSL_DIR}\wslc.exe"
    DetailPrint "$(draggySandboxSettingUp)"
    SetDetailsView show
    nsExec::ExecToLog '"${APP}" --set-up-sandbox'
    Pop $0
    ${If} $0 != 0
      DetailPrint "$(draggySandboxNotSetUp)"
      MessageBox MB_ICONINFORMATION|MB_OK "$(draggySandboxNotSetUp)" /SD IDOK
    ${EndIf}
  ${Else}
    !insertmacro DRAGGY_SETUP_WSL "${WSL_DIR}" "${SYSTEM_DIR}" "${DATA_DIR}"
  ${EndIf}
!macroend

; WSL 3 puts wslc.exe in WSL_DIR. That file decides, not wsl.exe's exit code: it exits 0 when it did nothing.
; Takes the folders as arguments so a test can stand in for WSL. Uses $0 and $1.
!macro DRAGGY_SETUP_WSL WSL_DIR SYSTEM_DIR DATA_DIR
  ${IfNot} ${FileExists} "${WSL_DIR}\wslc.exe"
    StrCpy $0 "--install --no-distribution"
    ${IfThen} ${FileExists} "${WSL_DIR}\wsl.exe" ${|} StrCpy $0 "--update" ${|}
    DetailPrint "$(draggyWslInstalling)"
    ; The installer is 32-bit, and System32 would otherwise lead to SysWOW64, which has no wsl.exe.
    ${DisableX64FSRedirection}
    ; Hidden: wslc.exe below decides whether it worked, and the console closes with whatever it printed.
    ExecShellWait "runas" "${SYSTEM_DIR}\wsl.exe" "$0" SW_HIDE
    ${EnableX64FSRedirection}
    ; After the UAC prompt Windows leaves Explorer in front, which would hide the message box below.
    BringToFront
    ${If} ${FileExists} "${WSL_DIR}\wslc.exe"
      ; WSL needs a restart before the import, and after it the app imports as the user.
      !insertmacro DRAGGY_REQUEST_SANDBOX "${DATA_DIR}"
      ${IfThen} $0 != "--update" ${|} SetRebootFlag true ${|}
    ${Else}
      DetailPrint "$(draggyWslNotSetUp)"
      MessageBox MB_ICONINFORMATION|MB_OK "$(draggyWslNotSetUp)" /SD IDOK
    ${EndIf}
  ${EndIf}
!macroend

; English is the installer's only language; 1033 is its id, since LANG_ENGLISH is defined only further down.
LangString draggySandboxSettingUp 1033 "Downloading and setting up the command sandbox. This takes a few minutes."
LangString draggySandboxNotSetUp 1033 "The command sandbox was not set up. Draggy still works and asks before each command it runs. When it starts, it says why and offers to set up the sandbox."
LangString draggyWslInstalling 1033 "Setting up WSL for the command sandbox. Windows asks for administrator rights."
LangString draggyWslNotSetUp 1033 "The command sandbox was not set up, because WSL could not be installed or updated. Draggy still works and asks before each command it runs. To set up the sandbox later, run this installer again."
