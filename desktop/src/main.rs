#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod dictation;
mod mic;
mod mouse;
mod typing;

use std::error::Error;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use harfnevis::app::{App, Dictation, default_data_dir};
use harfnevis::server::{self, Config};
use serde_json::json;
use tauri::menu::{CheckMenuItem, Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::webview::DownloadEvent;
use tauri::{AppHandle, LogicalSize, Manager, PhysicalPosition, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_updater::UpdaterExt;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutEvent, ShortcutState};

use dictation::Command;

/// Fixed, so that other programs can be set up to use it.
const PORT: u16 = 8178;
/// The bar is a round button at rest and grows only while there is more to show.
const REST: (f64, f64) = (40.0, 40.0);
const AFTER: (f64, f64) = (92.0, 40.0);
const WIDE: (f64, f64) = (400.0, 40.0);
/// Shown in the tray menu when there is a new version.
type UpdateItem = MenuItem<tauri::Wry>;
type BarItem = CheckMenuItem<tauri::Wry>;

/// Whether the bar shows a dictation.
static LISTENING: AtomicBool = AtomicBool::new(false);

type Commands = Mutex<Sender<Command>>;
/// The mouse buttons in use as shortcuts.
type MouseGrabs = Mutex<Vec<mouse::Grab>>;

fn send(app: &AppHandle, c: Command) {
    if let Some(s) = app.try_state::<Commands>() {
        let _ = s.lock().unwrap_or_else(|e| e.into_inner()).send(c);
    }
}

/// The main window exists only while it is open: a hidden web page would still take a lot of memory.
fn open_main(handle: &AppHandle) -> Result<(), Box<dyn Error>> {
    if let Some(w) = handle.get_webview_window("main") {
        w.unminimize()?;
        w.show()?;
        w.set_focus()?;
        return Ok(());
    }
    let downloads = handle.path().download_dir().ok();
    let notices = handle.state::<Arc<App>>().inner().clone();
    WebviewWindowBuilder::new(handle, "main", page(handle, "")?)
        .title("Harfnevis")
        .inner_size(1080.0, 760.0)
        .min_inner_size(380.0, 480.0)
        .disable_drag_drop_handler() // the page takes dropped files itself
        .on_download(move |_, e| {
            match e {
                DownloadEvent::Requested { destination, .. } => {
                    if let (Some(dir), Some(name)) = (&downloads, destination.file_name().map(ToOwned::to_owned)) {
                        *destination = dir.join(name);
                    }
                }
                DownloadEvent::Finished { path: Some(p), success: true, .. } => notices.send(json!({"type": "notice", "text": p.to_string_lossy()})),
                _ => {}
            }
            true
        })
        .build()?;
    Ok(())
}

fn page(handle: &AppHandle, path: &str) -> Result<WebviewUrl, Box<dyn Error>> {
    Ok(WebviewUrl::External(format!("http://{}/{path}", *handle.state::<SocketAddr>()).parse()?))
}

/// From a menu or another start of the program. On its own thread: building a window waits for the event loop, which
/// is what calls here.
fn show_main(handle: &AppHandle) {
    let handle = handle.clone();
    std::thread::spawn(move || {
        if let Err(e) = open_main(&handle) {
            eprintln!("window: {e}");
        }
    });
}

/// Where the small window was put by the program, to tell when the user moves it.
type Placed = Mutex<Option<PhysicalPosition<i32>>>;

fn overlay_file(app: &App) -> std::path::PathBuf {
    app.data.join("overlay.json")
}

/// Remembers where the user dragged the small window.
fn keep_position(handle: &AppHandle, app: &App) {
    let Some(at) = handle.get_webview_window("overlay").and_then(|w| w.outer_position().ok()) else { return };
    if *handle.state::<Placed>().lock().unwrap_or_else(|e| e.into_inner()) != Some(at)
        && handle.get_webview_window("overlay").is_some_and(|w| w.is_visible().unwrap_or(false))
        && let Err(e) = std::fs::write(overlay_file(app), json!([at.x, at.y]).to_string())
    {
        eprintln!("overlay position: {e}");
    }
}

/// Shows the bar where the user left it, or in the lower right corner of the screen the mouse is on. It never takes the focus from
/// the program being typed into.
fn show_overlay(handle: &AppHandle, app: &App, size: (f64, f64)) {
    let Some(w) = handle.get_webview_window("overlay") else { return };
    keep_position(handle, app);
    if !app.settings().dictation.bar {
        let _ = w.hide();
        return;
    }
    let monitor = |x: f64, y: f64| handle.monitor_from_point(x, y).ok().flatten();
    let kept: Option<(i32, i32)> = std::fs::read(overlay_file(app)).ok().and_then(|b| serde_json::from_slice(&b).ok());
    // A screen that is gone does not count.
    let kept = kept.and_then(|(x, y)| Some((x, y, monitor(f64::from(x) + 20.0, f64::from(y) + 20.0)?)));
    let mouse = || handle.cursor_position().ok().and_then(|p| monitor(p.x, p.y)).or_else(|| handle.primary_monitor().ok().flatten());
    if let Some((x, y, m)) = kept.or_else(|| mouse().map(|m| (i32::MAX, i32::MAX, m))) {
        let (area, scale) = (m.work_area(), m.scale_factor());
        let gap = if x == i32::MAX { 16.0 } else { 0.0 };
        let fit = |v: i32, start: i32, length: u32, size: f64| v.min(start + length as i32 - ((size + gap) * scale) as i32).max(start);
        let at = PhysicalPosition::new(fit(x, area.position.x, area.size.width, size.0), fit(y, area.position.y, area.size.height, size.1));
        let _ = w.set_size(LogicalSize::new(size.0, size.1));
        let _ = w.set_position(at);
        *handle.state::<Placed>().lock().unwrap_or_else(|e| e.into_inner()) = Some(at);
    }
    let _ = w.show();
}

/// The tray icon turns red while listening: with the bar closed it is all there is to see.
fn show_listening(handle: &AppHandle, app: &App, on: bool) {
    LISTENING.store(on, Ordering::Relaxed);
    show_overlay(handle, app, if on { WIDE } else { AFTER });
    let (Some(tray), Some(icon)) = (handle.tray_by_id("main"), handle.default_window_icon()) else { return };
    let mut pixels = icon.rgba().to_vec();
    if on {
        for p in pixels.as_chunks_mut::<4>().0 {
            (p[0], p[2]) = (p[0].max(p[1]).max(200), p[2] / 2);
            p[1] /= 2;
        }
    }
    let _ = tray.set_icon(Some(tauri::image::Image::new_owned(pixels, icon.width(), icon.height())));
}

/// Looks for a new version at the start and once a day. It is installed only when the user says so.
async fn watch_updates(handle: AppHandle, app: Arc<App>) {
    loop {
        let found = match handle.updater() {
            Ok(u) => u.check().await.ok().flatten(),
            Err(_) => None,
        };
        if let Some(u) = found {
            *app.update.lock().unwrap_or_else(|e| e.into_inner()) = Some(u.version.clone());
            app.send(json!({"type": "update", "version": u.version}));
            let item = handle.state::<UpdateItem>();
            let _ = item.set_text(format!("{} {}", local("نصب نسخهٔ", "Install version"), u.version));
            let _ = item.set_enabled(true);
        }
        tokio::time::sleep(std::time::Duration::from_secs(24 * 3600)).await;
    }
}

fn update(handle: &AppHandle, app: &Arc<App>) {
    let (handle, app) = (handle.clone(), app.clone());
    tauri::async_runtime::spawn(async move {
        let result = async {
            if let Some(u) = handle.updater()?.check().await? {
                u.download_and_install(|_, _| {}, || {}).await?;
                handle.restart();
            }
            Ok::<_, tauri_plugin_updater::Error>(())
        };
        if let Err(e) = result.await {
            app.send(json!({"type": "notice", "text": e.to_string()}));
        }
    });
}

fn local(fa: &'static str, en: &'static str) -> &'static str {
    if sys_locale::get_locale().is_some_and(|l| l.starts_with("fa")) { fa } else { en }
}

/// Makes the shortcuts from the settings the only ones. A taken or unknown one is reported in the window.
fn set_shortcuts(handle: &AppHandle, app: &App, d: &Dictation) {
    let _ = handle.global_shortcut().unregister_all();
    let grabs = handle.state::<MouseGrabs>();
    let mut grabs = grabs.lock().unwrap_or_else(|e| e.into_inner());
    grabs.clear();
    let extra = d.shortcuts.iter().map(|s| (s.hotkey.as_str(), Some(s.mode.clone())));
    for (hotkey, mode) in std::iter::once((d.hotkey.as_str(), None)).chain(extra) {
        let command = move |down: bool| if down { Command::Press(mode.clone()) } else { Command::Release };
        let result = match mouse::Button::parse(hotkey) {
            Some(button) => {
                let h = handle.clone();
                mouse::Grab::new(button, move |down| send(&h, command(down))).map(|g| grabs.push(g)).map_err(|e| format!("{e:#}"))
            }
            None => {
                let on = move |app: &AppHandle, _: &_, e: ShortcutEvent| send(app, command(e.state == ShortcutState::Pressed));
                handle.global_shortcut().on_shortcut(hotkey, on).map_err(|e| e.to_string())
            }
        };
        if let Err(e) = result {
            app.send(json!({"type": "notice", "text": format!("{hotkey}: {e}")}));
            eprintln!("shortcut {hotkey}: {e}");
        }
    }
}

fn setup(tauri: &mut tauri::App) -> Result<(), Box<dyn Error>> {
    let handle = tauri.handle().clone();
    let app: Arc<App> = App::open(std::env::var_os("HARFNEVIS_DATA").map_or_else(default_data_dir, Into::into), None)?;
    app.start()?;

    // The window shows the same web app that a server has.
    let any = |port| SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let listener = tauri::async_runtime::block_on(async {
        match server::bind(any(PORT)).await {
            Ok(l) => Ok(l),
            Err(_) => server::bind(any(0)).await, // taken: any free one
        }
    })?;
    let addr = listener.local_addr()?;
    let config = Config { addr, key: None, microphone: Some(Arc::new(mic::open)) };
    let served = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(e) = server::serve(listener, served, config, std::future::pending()).await {
            eprintln!("server: {e:#}");
        }
    });

    tauri.manage(addr);
    tauri.manage(app.clone());
    if !std::env::args().any(|a| a == "--hidden") {
        open_main(&handle)?;
    }
    let bar = WebviewWindowBuilder::new(tauri, "overlay", page(&handle, "overlay.html")?)
        .title("Harfnevis")
        .inner_size(REST.0, REST.1)
        .decorations(false)
        .transparent(true)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .visible_on_all_workspaces(true)
        .focused(false)
        .focusable(false)
        .visible(false);
    // Only here the system blurs what is behind a window without the focus; elsewhere it is plainly translucent.
    #[cfg(target_os = "macos")]
    let bar = {
        use tauri::window::{Effect, EffectState, EffectsBuilder};
        bar.effects(EffectsBuilder::new().effect(Effect::HudWindow).state(EffectState::Active).radius(12.0).build())
    };
    bar.build()?;

    tauri.manage::<Placed>(Mutex::default());
    tray(tauri, &app)?;
    let (overlay, shown) = (handle.clone(), app.clone());
    let commands = dictation::start(app.clone(), move |on| show_listening(&overlay, &shown, on))?;
    tauri.manage::<Commands>(Mutex::new(commands));
    tauri.manage::<MouseGrabs>(Mutex::default());

    show_overlay(&handle, &app, REST);
    let mut current = app.settings();
    set_shortcuts(&handle, &app, &current.dictation);
    let (h, a) = (handle.clone(), app.clone());
    let mut events = app.events.subscribe();
    tauri::async_runtime::spawn(async move {
        use tokio::sync::broadcast::error::RecvError;
        loop {
            match events.recv().await {
                Ok(e) if e["type"] == "desktop" => {
                    let busy = LISTENING.load(Ordering::Relaxed);
                    match e["command"].as_str().unwrap_or("") {
                        "toggle" => send(&h, Command::Toggle),
                        "send" => send(&h, Command::Send),
                        "menu" if !busy => show_overlay(&h, &a, WIDE),
                        "idle" if !busy => show_overlay(&h, &a, REST),
                        "open" => show_main(&h),
                        "update" if !busy => update(&h, &a),
                        _ => {}
                    }
                    continue;
                }
                Ok(e) if e["type"] != "settings" => continue,
                Err(RecvError::Closed) => return,
                _ => {}
            }
            let new = a.settings();
            if new.dictation.hotkey != current.dictation.hotkey || new.dictation.shortcuts != current.dictation.shortcuts {
                set_shortcuts(&h, &a, &new.dictation);
            }
            if new.dictation.mode != current.dictation.mode {
                send(&h, Command::Switch);
            }
            if new.dictation.bar != current.dictation.bar {
                show_overlay(&h, &a, if LISTENING.load(Ordering::Relaxed) { WIDE } else { REST });
                let _ = h.state::<BarItem>().set_checked(new.dictation.bar);
            }
            current = new;
        }
    });
    tauri::async_runtime::spawn(watch_updates(handle.clone(), app.clone()));
    Ok(())
}

fn tray(tauri: &tauri::App, state: &Arc<App>) -> Result<(), Box<dyn Error>> {
    let t = local;
    let open = MenuItem::with_id(tauri, "open", t("باز کردن حرف‌نویس", "Open Harfnevis"), true, None::<&str>)?;
    let dictate = MenuItem::with_id(tauri, "dictate", t("شروع یا پایان تایپ صوتی", "Start or stop dictation"), true, None::<&str>)?;
    let login = CheckMenuItem::with_id(tauri, "login", t("اجرا با روشن شدن سیستم", "Start with the system"), true, tauri.autolaunch().is_enabled().unwrap_or(false), None::<&str>)?;
    let bar = CheckMenuItem::with_id(tauri, "bar", t("دکمهٔ شناور", "Floating button"), true, state.settings().dictation.bar, None::<&str>)?;
    let new_version = MenuItem::with_id(tauri, "update", t("نسخهٔ تازه‌ای نیست", "Up to date"), false, None::<&str>)?;
    tauri.manage::<BarItem>(bar.clone());
    tauri.manage::<UpdateItem>(new_version.clone());
    let state = state.clone();
    let quit = MenuItem::with_id(tauri, "quit", t("خروج", "Quit"), true, None::<&str>)?;
    let mut builder = TrayIconBuilder::with_id("main")
        .tooltip(t("حرف‌نویس", "Harfnevis"))
        .menu(&Menu::with_items(tauri, &[&open, &dictate, &bar, &login, &new_version, &quit])?)
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, e| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                show_main(tray.app_handle());
            }
        })
        .on_menu_event(move |app, e| match e.id().as_ref() {
            "open" => show_main(app),
            "dictate" => send(app, Command::Toggle),
            "login" => {
                let auto = app.autolaunch();
                let result = if auto.is_enabled().unwrap_or(false) { auto.disable() } else { auto.enable() };
                if let Err(e) = result {
                    eprintln!("autostart: {e}");
                }
                let _ = login.set_checked(auto.is_enabled().unwrap_or(false));
            }
            "bar" => {
                let mut s = state.settings();
                s.dictation.bar = !s.dictation.bar;
                if let Err(e) = state.set_settings(s) {
                    eprintln!("settings: {e:#}");
                }
            }
            "update" if !LISTENING.load(Ordering::Relaxed) => update(app, &state),
            "quit" => app.exit(0),
            _ => {}
        });
    if let Some(icon) = tauri.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(tauri)?;
    Ok(())
}

/// Whatever the user is doing goes first: recognition must not make the computer feel slow.
fn be_modest() {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, GetCurrentProcess, SetPriorityClass};
        // SAFETY: a plain Win32 call on this process.
        unsafe { SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS) };
    }
}

fn main() {
    be_modest();
    harfnevis::engine::init_tls();
    let result = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| show_main(app)))
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, Some(vec!["--hidden"])))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .setup(setup)
        .on_window_event(|w, e| {
            // Closing the main window leaves the shortcut and the bar; the tray menu quits.
            if let WindowEvent::CloseRequested { api, .. } = e
                && w.label() == "overlay"
            {
                api.prevent_close();
            }
        })
        .run(tauri::generate_context!());
    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
