// A console window behind the release build would just be noise.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> std::process::ExitCode {
    if let Some(code) = draggy_win::headless() {
        return code;
    }
    draggy_win::run();
    std::process::ExitCode::SUCCESS
}
