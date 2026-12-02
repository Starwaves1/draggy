//! Updater channels: the state stream, the check on request and the install trigger.
//! Checks run at launch and every six hours; a download starts only when the user asks to install.
//! Each check also asks the local engine's own updater, which stages llama.cpp builds by itself.
//! With "Auto-update at startup" off, checks still run but nothing installs, downloads or swaps by itself.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde::Serialize;
use serde_json::{Value, json};
use tauri::{AppHandle, Manager};
use tauri_plugin_updater::{Error, Update, UpdaterExt};

use super::{IpcError, Registry, emit};
use crate::AppState;

const CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
/// Per request, so a stalled connection fails the check instead of holding it forever. The window names it.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const CHANNEL: &str = "updater-state";
/// When a check last got an answer, in milliseconds, kept in the data folder.
const CHECKED_FILE: &str = "last-update-check.txt";
/// Left by Restart now, so the next launch swaps in the staged engine even with auto-update off.
const ENGINE_SWAP_FILE: &str = "engine-swap-requested";

pub fn register_all(registry: &mut Registry) {
    register!(registry, "updater:state" => state);
    register!(registry, "updater:check" => check_now);
    register!(registry, "updater:install" => install);
    register!(registry, "updater:restart" => restart);
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    status: &'static str,
    version: Option<String>,
    percent: u8,
    notes: Option<String>,
    released_at: Option<i64>,
    /// Bytes to download, when the feed says.
    size: Option<u64>,
    /// With status "error": "check", "download" or "install".
    failed: Option<&'static str>,
    /// Why, as a code the window words: timeout, unreachable, server, feed or other.
    reason: Option<&'static str>,
    /// A local engine build staged for the next launch.
    engine: Option<String>,
    checked_at: Option<i64>,
}

impl State {
    const fn idle() -> Self {
        Self {
            status: "idle",
            version: None,
            percent: 0,
            notes: None,
            released_at: None,
            size: None,
            failed: None,
            reason: None,
            engine: None,
            checked_at: None,
        }
    }
}

static STATE: Mutex<State> = Mutex::new(State::idle());
/// Set by the first `start`, so the launch check runs once whichever of boot or setup comes first.
/// Until then updates are held, and a check on request does nothing.
static STARTED: AtomicBool = AtomicBool::new(false);
static ENGINE_CHECKING: AtomicBool = AtomicBool::new(false);
static FOUND: Mutex<Option<Arc<Update>>> = Mutex::new(None);

async fn state(app: AppHandle, _args: Vec<Value>) -> Result<Value, IpcError> {
    Ok(json!(published(&app)))
}

/// The Settings button's check, of the app and the local engine. Does nothing while updates are held.
/// `{ auto: true }` is the window's own check on reconnecting, which leaves the engine to its pace.
async fn check_now(app: AppHandle, args: Vec<Value>) -> Result<Value, IpcError> {
    let auto = args
        .first()
        .and_then(|o| o.get("auto"))
        .and_then(Value::as_bool)
        == Some(true);
    if STARTED.load(Ordering::SeqCst) {
        check(&app, !auto).await;
    }
    Ok(json!(published(&app)))
}

/// Whether a check may run from this status: not while one runs or an update is on its way in.
fn checkable(status: &str) -> bool {
    !matches!(
        status,
        "disabled" | "checking" | "downloading" | "installing"
    )
}

/// Downloads the found update, installs it and restarts. A download starts only here.
async fn install(app: AppHandle, _args: Vec<Value>) -> Result<Value, IpcError> {
    let now = snapshot();
    if may_install(now.status, now.version.as_deref(), &current_version(&app)) {
        start_install(&app);
    }
    Ok(json!(published(&app)))
}

/// Restarts so a staged engine is swapped in before anything starts it.
async fn restart(app: AppHandle, _args: Vec<Value>) -> Result<Value, IpcError> {
    if let Some(state) = app.try_state::<AppState>()
        && let Err(error) = std::fs::write(state.storage.data_dir().join(ENGINE_SWAP_FILE), "")
    {
        warn(
            &app,
            "engine swap request not saved",
            Some(error.to_string()),
        );
    }
    crate::begin_quit(&app, true);
    Ok(Value::Null)
}

/// The "Auto-update at startup" setting, read from the saved settings so the splash has it before any window.
pub(crate) fn auto_update(data_dir: &Path) -> bool {
    auto_update_in(crate::theme::saved_settings(&data_dir.join("draggy.db")).as_deref())
}

/// On unless the settings say `autoUpdate: false`; missing or broken settings keep the default.
fn auto_update_in(raw: Option<&str>) -> bool {
    raw.and_then(|raw| serde_json::from_str::<Value>(raw).ok())
        .and_then(|settings| settings.get("autoUpdate")?.as_bool())
        != Some(false)
}

/// The engine updater downloads by itself only with auto-update on; the user's own check always runs it.
fn engine_checks(forced: bool, auto: bool) -> bool {
    forced || auto
}

/// A staged engine build is swapped in at launch by itself only with auto-update on, or after Restart now.
pub(crate) fn swaps_engine(auto: bool, asked: bool) -> bool {
    auto || asked
}

/// Whether the last run asked for the engine swap, clearing the request.
pub(crate) fn take_engine_swap_request(data_dir: &Path) -> bool {
    std::fs::remove_file(data_dir.join(ENGINE_SWAP_FILE)).is_ok()
}

/// Starts the launch check and the six-hour checks. Disabled in debug builds. Only the first call starts them.
pub fn start(app: &AppHandle) {
    start_with(app, Duration::ZERO);
}

/// The six-hour checks without the launch check, which the splash has already run.
pub fn start_after_launch_check(app: &AppHandle) {
    start_with(app, CHECK_INTERVAL);
}

/// The updater with a request timeout, and the exit hook the installer hand-off needs: on Windows the
/// install ends the process itself, so nothing else would stop the children or write the exit marker.
pub(crate) fn updater_with(
    app: &AppHandle,
    timeout: Duration,
) -> tauri_plugin_updater::Result<tauri_plugin_updater::Updater> {
    let exiting = app.clone();
    app.updater_builder()
        .timeout(timeout)
        .on_before_exit(move || crate::shutdown(&exiting))
        .build()
}

/// An update the splash found but the user started without, offered in the app like a found one.
pub(crate) fn adopt(app: &AppHandle, update: Update) {
    record_check(app);
    offer(app, update);
}

/// What the splash's launch check found, so the tab shows it: an answer is a check, a failure has its reason.
pub(crate) fn launch_checked(app: &AppHandle, result: Result<(), &Error>) {
    match result {
        Ok(()) => {
            record_check(app);
            set(app, |s| s.status = "current");
        }
        Err(error) => fail(app, "check", reason_of(error)),
    }
}

fn start_with(app: &AppHandle, first_delay: Duration) {
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    if cfg!(debug_assertions) {
        set(app, |s| s.status = "disabled");
        return;
    }
    if app.updater().is_err() {
        warn(app, "updater plugin unavailable", None);
        set(app, |s| s.status = "disabled");
        return;
    }
    // The engine keeps its own three-day pace, so it is asked at every launch and with every app check.
    check_engine(app, false);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(first_delay).await;
        loop {
            check(&app, false).await;
            tokio::time::sleep(CHECK_INTERVAL).await;
        }
    });
}

fn snapshot() -> State {
    lock(&STATE).clone()
}

/// The state with the stored time of the last answered check, as the window gets it.
fn published(app: &AppHandle) -> State {
    State {
        checked_at: checked_file(app).and_then(|file| read_checked(&file)),
        ..snapshot()
    }
}

fn read_checked(file: &Path) -> Option<i64> {
    std::fs::read_to_string(file).ok()?.trim().parse().ok()
}

fn checked_file(app: &AppHandle) -> Option<PathBuf> {
    let state = app.try_state::<AppState>()?;
    Some(state.storage.data_dir().join(CHECKED_FILE))
}

fn record_check(app: &AppHandle) {
    if let Some(file) = checked_file(app)
        && let Err(error) = write_checked(&file, crate::engines::now_ms())
    {
        warn(app, "last check time not saved", Some(error.to_string()));
    }
}

fn write_checked(file: &Path, ms: i64) -> std::io::Result<()> {
    std::fs::write(file, ms.to_string())
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Applies a change to the state and pushes the result to the window.
fn set(app: &AppHandle, change: impl FnOnce(&mut State)) {
    change(&mut lock(&STATE));
    emit(app, CHANNEL, json!(published(app)));
}

fn fail(app: &AppHandle, failed: &'static str, reason: &'static str) {
    set(app, |s| {
        s.status = "error";
        s.failed = Some(failed);
        s.reason = Some(reason);
    });
}

fn current_version(app: &AppHandle) -> String {
    app.package_info().version.to_string()
}

// The endpoint is `releases/latest/download/latest-<os>.json`: each b-N release carries every system's feed under its own name.
/// `forced` is the user's own check, which the engine updater runs even inside its three days.
async fn check(app: &AppHandle, forced: bool) {
    if !checkable(snapshot().status) {
        return;
    }
    check_engine(app, forced);
    set(app, |s| {
        s.status = "checking";
        s.failed = None;
        s.reason = None;
    });
    let found = match updater_with(app, REQUEST_TIMEOUT) {
        Ok(updater) => updater.check().await,
        Err(error) => Err(error),
    };
    match found {
        Ok(Some(update)) => {
            record_check(app);
            offer(app, update);
        }
        Ok(None) => {
            record_check(app);
            set(app, |s| s.status = "current");
        }
        Err(error) => {
            warn(app, "update check failed", Some(error.to_string()));
            fail(app, "check", reason_of(&error));
        }
    }
}

/// Asks the engine updater in the background, which stages a newer llama.cpp build for the next launch.
fn check_engine(app: &AppHandle, force: bool) {
    let auto = app
        .try_state::<AppState>()
        .is_none_or(|state| auto_update(state.storage.data_dir()));
    if !engine_checks(force, auto) {
        let staged = super::gguf::staged_engine(app);
        return set(app, |s| s.engine = staged);
    }
    if ENGINE_CHECKING.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let staged = super::gguf::check_engine(&app, force).await;
        ENGINE_CHECKING.store(false, Ordering::SeqCst);
        set(&app, |s| s.engine = staged);
    });
}

fn offer(app: &AppHandle, update: Update) {
    let current = current_version(app);
    if !is_newer(&update.version, &current) {
        set(app, |s| s.status = "current");
        return;
    }
    let version = update.version.clone();
    let notes = notes_text(update.body.as_deref());
    let released_at = update
        .date
        .map(|date| date.unix_timestamp().saturating_mul(1000));
    let size = feed_size(&update.raw_json, update.download_url.as_str());
    *lock(&FOUND) = Some(Arc::new(update));
    set(app, |s| {
        s.status = "available";
        s.version = Some(version);
        s.notes = notes;
        s.released_at = released_at;
        s.size = size;
        s.failed = None;
        s.reason = None;
    });
}

/// Downloads the found update, publishing progress, then installs it and restarts.
fn start_install(app: &AppHandle) {
    let Some(update) = lock(&FOUND).clone() else {
        return;
    };
    set(app, |s| {
        s.status = "downloading";
        s.percent = 0;
    });
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut downloaded: u64 = 0;
        let mut last: u8 = 0;
        let progress_app = app.clone();
        let result = update
            .download(
                |chunk, total| {
                    downloaded = downloaded.saturating_add(chunk as u64);
                    let percent = percent_of(downloaded, total);
                    if percent != last {
                        last = percent;
                        set(&progress_app, |s| s.percent = percent);
                    }
                },
                || {},
            )
            .await;
        let bytes = match result {
            Ok(bytes) => bytes,
            Err(error) => {
                warn(&app, "update download failed", Some(error.to_string()));
                return fail(&app, "download", reason_of(&error));
            }
        };
        set(&app, |s| s.status = "installing");
        let outcome = tauri::async_runtime::spawn_blocking(move || update.install(bytes)).await;
        match outcome {
            Ok(Ok(())) => app.restart(),
            Ok(Err(error)) => {
                warn(&app, "update install failed", Some(error.to_string()));
                fail(&app, "install", "other");
            }
            Err(error) => {
                warn(&app, "update install failed", Some(error.to_string()));
                fail(&app, "install", "other");
            }
        }
    });
}

fn warn(app: &AppHandle, message: &str, reason: Option<String>) {
    if let Some(state) = app.try_state::<AppState>() {
        state
            .diag
            .warn("updater", message, reason.map(|r| json!({ "reason": r })));
    }
}

/// What the user can do about a failure, as a code: wait for GitHub, fix the connection, or try later.
/// The error's own text stays in the log.
fn reason_of(error: &Error) -> &'static str {
    match error {
        Error::Reqwest(error) if error.is_timeout() => "timeout",
        Error::Reqwest(error) if error.is_connect() => "unreachable",
        Error::Reqwest(_) | Error::Network(_) | Error::ReleaseNotFound => "server",
        Error::Serialization(_)
        | Error::Semver(_)
        | Error::TargetNotFound(_)
        | Error::TargetsNotFound(_)
        | Error::Minisign(_)
        | Error::Base64(_)
        | Error::SignatureUtf8(_)
        | Error::SignedVersionMismatch { .. }
        | Error::MissingSignedVersion => "feed",
        _ => "other",
    }
}

/// The size the feed gives for the file this update downloads; older feeds have none.
/// Found by URL: the updater's `target` is only the OS, not the feed's `linux-x86_64` style key.
fn feed_size(feed: &Value, url: &str) -> Option<u64> {
    feed.get("platforms")?
        .as_object()?
        .values()
        .find(|entry| entry.get("url").and_then(Value::as_str) == Some(url))?
        .get("size")?
        .as_u64()
}

fn may_install(status: &str, version: Option<&str>, current: &str) -> bool {
    status == "available" && version.is_some_and(|v| is_newer(v, current))
}

/// Numeric MAJOR.MINOR.PATCH comparison. Pre-release tags are ignored; unparseable versions are never newer.
pub(crate) fn is_newer(candidate: &str, current: &str) -> bool {
    match (core_version(candidate), core_version(current)) {
        (Some(a), Some(b)) => a > b,
        _ => false,
    }
}

fn core_version(version: &str) -> Option<[u64; 3]> {
    let core = version
        .trim()
        .trim_start_matches('v')
        .split(['-', '+'])
        .next()?;
    let mut parts = core.split('.').map(|part| part.parse::<u64>().ok());
    let parsed = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(parsed)
}

/// Release notes with surrounding whitespace removed; blank notes are no notes.
fn notes_text(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

/// Whole-number percent, rounded, capped at 100. Unknown total reads as 0.
fn percent_of(downloaded: u64, total: Option<u64>) -> u8 {
    match total {
        Some(total) if total > 0 => {
            (downloaded.saturating_mul(100).saturating_add(total / 2) / total).min(100) as u8
        }
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_check_on_request_leaves_downloads_and_dev_builds_alone() {
        for status in ["idle", "current", "available", "error"] {
            assert!(checkable(status), "{status}");
        }
        for status in ["disabled", "checking", "downloading", "installing"] {
            assert!(!checkable(status), "{status}");
        }
    }

    #[test]
    fn newer_compares_numbers_not_text() {
        assert!(is_newer("3.0.6", "3.0.5"));
        assert!(is_newer("3.10.0", "3.9.9"));
        assert!(is_newer("v4.0.0", "3.99.99"));
        assert!(!is_newer("3.0.5", "3.0.5"));
        assert!(!is_newer("3.0.4", "3.0.5"));
    }

    #[test]
    fn unparseable_versions_are_never_newer() {
        assert!(!is_newer("3.0", "3.0.5"));
        assert!(!is_newer("", "3.0.5"));
        assert!(!is_newer("3.0.6", "x.y.z"));
    }

    #[test]
    fn notes_are_trimmed_and_blank_is_none() {
        assert_eq!(
            notes_text(Some("  Fixed things \n")),
            Some("Fixed things".to_owned())
        );
        assert_eq!(notes_text(Some("   ")), None);
        assert_eq!(notes_text(None), None);
    }

    #[test]
    fn percent_rounds_and_caps() {
        assert_eq!(percent_of(0, Some(200)), 0);
        assert_eq!(percent_of(1, Some(3)), 33);
        assert_eq!(percent_of(2, Some(3)), 67);
        assert_eq!(percent_of(300, Some(200)), 100);
        assert_eq!(percent_of(50, None), 0);
    }

    #[test]
    fn install_runs_only_for_a_found_newer_update() {
        assert!(may_install("available", Some("3.0.6"), "3.0.5"));
        assert!(!may_install("available", Some("3.0.5"), "3.0.5"));
        assert!(!may_install("idle", Some("3.0.6"), "3.0.5"));
        assert!(!may_install("downloading", Some("3.0.6"), "3.0.5"));
        assert!(!may_install("available", None, "3.0.5"));
    }

    #[test]
    fn the_size_comes_from_the_feed_entry_the_update_downloads() {
        let feed = json!({ "platforms": {
            "linux-x86_64": { "url": "https://x/a.AppImage", "size": 190_000_000 },
            "linux-x86_64-deb": { "url": "https://x/a.deb", "size": 90_000_000 },
            "windows-x86_64": { "url": "https://x/a.exe" }
        }});
        assert_eq!(feed_size(&feed, "https://x/a.AppImage"), Some(190_000_000));
        assert_eq!(feed_size(&feed, "https://x/a.deb"), Some(90_000_000));
        assert_eq!(feed_size(&feed, "https://x/a.exe"), None);
        assert_eq!(feed_size(&feed, "https://x/other"), None);
    }

    #[test]
    fn the_last_check_time_survives_a_restart() {
        let dir = tempfile::tempdir().expect("temp dir");
        let file = dir.path().join(CHECKED_FILE);
        assert_eq!(read_checked(&file), None);
        write_checked(&file, 1_764_678_720_000).expect("write");
        assert_eq!(read_checked(&file), Some(1_764_678_720_000));
        std::fs::write(&file, "garbage").expect("write");
        assert_eq!(read_checked(&file), None);
    }

    #[test]
    fn failures_become_reasons_without_their_text() {
        assert_eq!(reason_of(&Error::ReleaseNotFound), "server");
        assert_eq!(reason_of(&Error::Network("403 Forbidden".into())), "server");
        assert_eq!(
            reason_of(&Error::TargetNotFound("linux-x86_64".into())),
            "feed"
        );
        assert_eq!(reason_of(&Error::EmptyEndpoints), "other");
    }

    #[test]
    fn auto_update_is_on_unless_turned_off() {
        assert!(auto_update_in(None));
        assert!(auto_update_in(Some("not json")));
        assert!(auto_update_in(Some(r#"{"theme":"dark"}"#)));
        assert!(auto_update_in(Some(r#"{"autoUpdate":true}"#)));
        assert!(!auto_update_in(Some(r#"{"autoUpdate":false}"#)));
    }

    #[test]
    fn the_setting_is_read_from_the_saved_settings_after_a_restart() {
        let dir = tempfile::tempdir().expect("temp dir");
        assert!(auto_update(dir.path()));
        let conn = rusqlite::Connection::open(dir.path().join("draggy.db")).expect("db");
        conn.execute_batch("CREATE TABLE kv (key TEXT PRIMARY KEY, value TEXT)")
            .expect("table");
        conn.execute(
            "INSERT INTO kv VALUES ('draggy_settings', ?1)",
            [r#"{"autoUpdate":false}"#],
        )
        .expect("insert");
        drop(conn);
        assert!(!auto_update(dir.path()));
    }

    #[test]
    fn with_auto_update_off_the_engine_updates_only_on_request() {
        assert!(engine_checks(false, true));
        assert!(!engine_checks(false, false));
        assert!(engine_checks(true, false));
        assert!(swaps_engine(true, false));
        assert!(!swaps_engine(false, false));
        assert!(swaps_engine(false, true));
    }

    #[test]
    fn restart_now_is_remembered_for_one_launch() {
        let dir = tempfile::tempdir().expect("temp dir");
        assert!(!take_engine_swap_request(dir.path()));
        std::fs::write(dir.path().join(ENGINE_SWAP_FILE), "").expect("write");
        assert!(take_engine_swap_request(dir.path()));
        assert!(!take_engine_swap_request(dir.path()));
    }

    #[test]
    fn idle_state_has_the_windows_shape() {
        let value = json!(State::idle());
        assert_eq!(value["status"], "idle");
        assert_eq!(value["percent"], 0);
        for key in [
            "version",
            "notes",
            "releasedAt",
            "size",
            "failed",
            "reason",
            "engine",
            "checkedAt",
        ] {
            assert!(value[key].is_null(), "{key}");
        }
    }
}
