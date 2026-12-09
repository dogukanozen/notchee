#![windows_subsystem = "windows"]

mod apps;
mod hotkey;
mod store;

use std::sync::Mutex;

use notchee_core::channel::Channel;
use notchee_core::content::{Part, PillPlan};
use notchee_core::i18n;
use notchee_core::island::Metrics;
use notchee_core::settings::{PillSettings, Settings, TOUR_ARG, default_file};
use notchee_win::{display, startup};
use serde::Serialize;
use tauri::{Emitter, Manager};

/// the newest release page found by the last manual check, so the UI never passes a URL to `explorer.exe`.
static FOUND_UPDATE_URL: Mutex<Option<String>> = Mutex::new(None);

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    tauri::async_runtime::spawn_blocking(f).await.expect("background task panicked")
}

#[tauri::command]
async fn load() -> Settings {
    blocking(store::load).await
}

#[tauri::command]
async fn save(settings: Settings) -> Result<(), String> {
    blocking(move || store::save(settings)).await
}

#[tauri::command]
async fn apps() -> Vec<apps::App> {
    blocking(apps::list).await
}

#[tauri::command]
async fn icons(ids: Vec<String>, px: i32) -> Vec<apps::Icon> {
    blocking(move || apps::icons(ids, px)).await
}

#[tauri::command]
async fn record_hotkey() -> Result<Option<String>, String> {
    blocking(hotkey::record).await
}

#[tauri::command]
fn hotkey_taken(hotkey: String) -> bool {
    hotkey.parse().is_ok_and(notchee_win::hotkey::taken)
}

#[tauri::command]
fn cancel_hotkey() {
    hotkey::cancel();
}

#[tauri::command]
fn startup_enabled() -> bool {
    startup::enabled()
}

/// the Store build, which the Store updates; About shows a Store notice instead of GitHub update controls.
#[tauri::command]
fn packaged() -> bool {
    notchee_win::package::packaged()
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum UpdateCheck {
    UpToDate,
    LocalBuild,
    Available { version: String },
}

#[tauri::command]
async fn check_updates(channel: Channel) -> Result<UpdateCheck, String> {
    if notchee_win::package::packaged() {
        *FOUND_UPDATE_URL.lock().unwrap() = None;
        return Err("Store builds update through the Microsoft Store".into());
    }
    match blocking(move || notchee_win::update::check(channel, env!("CARGO_PKG_VERSION"))).await {
        Ok(notchee_win::update::Check::Available(release)) => {
            *FOUND_UPDATE_URL.lock().unwrap() = Some(release.url);
            Ok(UpdateCheck::Available { version: notchee_core::update::label(&release.tag) })
        }
        Ok(notchee_win::update::Check::UpToDate) => {
            *FOUND_UPDATE_URL.lock().unwrap() = None;
            Ok(UpdateCheck::UpToDate)
        }
        Ok(notchee_win::update::Check::LocalBuild) => {
            *FOUND_UPDATE_URL.lock().unwrap() = None;
            Ok(UpdateCheck::LocalBuild)
        }
        Err(e) => {
            *FOUND_UPDATE_URL.lock().unwrap() = None;
            notchee_win::report!("[Update] manual check failed: {e}");
            Err(e)
        }
    }
}

#[tauri::command]
fn open_update() -> Result<(), String> {
    let url = FOUND_UPDATE_URL.lock().unwrap().clone();
    if let Some(url) = url {
        std::process::Command::new("explorer.exe").arg(url).spawn().map(|_| ()).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
fn set_startup(on: bool) -> bool {
    startup::set(on);
    startup::enabled()
}

#[derive(Serialize)]
struct Locale {
    tag: &'static str,
    messages: i18n::Messages,
    /// every catalog with its own name; the page sorts them for the reader.
    languages: Vec<(&'static str, String)>,
}

/// the catalog for `[appearance] language`, merged over English so the page needs no fallback.
#[tauri::command]
fn locale(language: String) -> Locale {
    let tag = notchee_win::locale::resolve(&language);
    Locale {
        tag,
        messages: i18n::Catalog::new(tag).messages().clone(),
        languages: i18n::tags().map(|t| (t, i18n::name(t))).collect(),
    }
}

#[derive(Serialize)]
struct Display {
    number: u32,
    primary: bool,
    width: i32,
    height: i32,
}

#[tauri::command]
fn displays() -> Vec<Display> {
    display::list()
        .into_iter()
        .map(|d| Display { number: d.number, primary: d.primary, width: d.size.0, height: d.size.1 })
        .collect()
}

#[derive(Serialize)]
struct PillPart {
    id: &'static str,
    /// from the pill's left edge.
    left: f32,
    width: f32,
}

/// the closed pill with every part the settings place in it on show; `parts` is `None` for the line.
#[derive(Serialize)]
struct PillPreview {
    width: f32,
    content: f32,
    cap: f32,
    fits: bool,
    parts: Option<Vec<PillPart>>,
}

/// laid out by the core, so the page draws the island's own geometry instead of a copy of it.
#[tauri::command]
fn pill_plan(pill: PillSettings) -> PillPreview {
    let m = Metrics::default();
    let plan = PillPlan::new(&m, &pill, &Part::ALL);
    PillPreview {
        width: plan.as_ref().map_or(m.collapsed.0, |p| p.width),
        content: plan.as_ref().map_or(0.0, |p| p.content),
        cap: m.banner.0,
        fits: PillPlan::fits(&m, &pill),
        parts: plan.map(|p| {
            let part = |s: &notchee_core::content::Slot| PillPart {
                id: s.part.id(),
                left: s.anchor.edge(p.width) + s.offset,
                width: s.width,
            };
            p.slots.iter().map(part).collect()
        }),
    }
}

#[tauri::command]
fn edit_file() -> Result<(), String> {
    let file = notchee_win::store::path().ok_or("no settings folder")?;
    if !file.exists() {
        notchee_win::store::save(&default_file()).map_err(|e| e.to_string())?;
    }
    notchee_win::store::edit();
    Ok(())
}

#[tauri::command]
fn show_file() -> Result<(), String> {
    show(notchee_win::store::path().ok_or("no settings folder")?)
}

#[tauri::command]
fn show_log() -> Result<(), String> {
    show(notchee_win::log::path().ok_or("no settings folder")?)
}

/// selects the file in Explorer, or opens its folder while it doesn't exist yet.
fn show(file: std::path::PathBuf) -> Result<(), String> {
    let arg = if file.exists() {
        format!("/select,{}", file.display())
    } else {
        file.parent().unwrap().display().to_string()
    };
    std::process::Command::new("explorer.exe").arg(arg).spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[tauri::command]
fn tour_requested() -> bool {
    std::env::args().any(|a| a == TOUR_ARG)
}

/// `NOTCHEE_MARKS`: appends startup stage timings to that file.
#[tauri::command]
fn mark(label: String, t: f64) {
    use std::io::Write;
    let Some(path) = std::env::var_os("NOTCHEE_MARKS") else {
        return;
    };
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{label} {t:.0}");
    }
}

fn main() {
    notchee_win::log::start();
    if std::env::args().nth(1).as_deref() == Some(hotkey::CHILD_ARG) {
        hotkey::run_child();
        return;
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.show();
                let _ = w.set_focus();
            }
        }))
        .setup(|app| {
            notchee_win::store::adopt();
            let handle = app.handle().clone();
            notchee_win::store::watch(move || {
                if let Some(s) = store::changed() {
                    let _ = handle.emit("settings-changed", s);
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            load,
            save,
            locale,
            apps,
            icons,
            record_hotkey,
            cancel_hotkey,
            hotkey_taken,
            startup_enabled,
            set_startup,
            packaged,
            check_updates,
            open_update,
            displays,
            pill_plan,
            edit_file,
            show_file,
            show_log,
            tour_requested,
            mark
        ])
        .run(tauri::generate_context!())
        .expect("settings window failed to open");
}
