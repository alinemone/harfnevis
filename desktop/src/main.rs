#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod dictation;
mod mic;
mod mouse;
mod typing;

use std::error::Error;
use std::net::{Ipv4Addr, SocketAddr};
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
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutEvent, ShortcutState};

use dictation::Command;

/// Fixed, so that other programs can be set up to use it.
const PORT: u16 = 8178;
const OVERLAY: (f64, f64) = (520.0, 136.0);

type Commands = Mutex<Sender<Command>>;
/// The mouse buttons in use as shortcuts.
type MouseGrabs = Mutex<Vec<mouse::Grab>>;

fn send(app: &AppHandle, c: Command) {
    if let Some(s) = app.try_state::<Commands>() {
        let _ = s.lock().unwrap_or_else(|e| e.into_inner()).send(c);
    }
}

fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// At the bottom of the screen the mouse is on, without taking the focus from the program being typed into.
fn show_overlay(app: &AppHandle, visible: bool) {
    let Some(w) = app.get_webview_window("overlay") else { return };
    if !visible {
        let _ = w.hide();
        return;
    }
    let cursor = app.cursor_position().ok().and_then(|p| app.monitor_from_point(p.x, p.y).ok().flatten());
    if let Some(m) = cursor.or_else(|| app.primary_monitor().ok().flatten()) {
        let (area, scale) = (m.work_area(), m.scale_factor());
        let x = area.position.x + (f64::from(area.size.width) - OVERLAY.0 * scale) as i32 / 2;
        let y = area.position.y + area.size.height as i32 - ((OVERLAY.1 + 24.0) * scale) as i32;
        let _ = w.set_position(PhysicalPosition::new(x, y));
        let _ = w.set_size(LogicalSize::new(OVERLAY.0, OVERLAY.1));
    }
    let _ = w.show();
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
    let app = App::open(std::env::var_os("HARFNEVIS_DATA").map_or_else(default_data_dir, Into::into), None)?;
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

    let page = |path: &str| -> Result<WebviewUrl, Box<dyn Error>> { Ok(WebviewUrl::External(format!("http://{addr}/{path}").parse()?)) };
    let downloads = handle.path().download_dir().ok();
    let notices = app.clone();
    WebviewWindowBuilder::new(tauri, "main", page("")?)
        .title("Harfnevis")
        .inner_size(1080.0, 760.0)
        .min_inner_size(380.0, 480.0)
        .visible(!std::env::args().any(|a| a == "--hidden"))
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
    WebviewWindowBuilder::new(tauri, "overlay", page("overlay.html")?)
        .title("Harfnevis")
        .inner_size(OVERLAY.0, OVERLAY.1)
        .decorations(false)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .visible_on_all_workspaces(true)
        .focused(false)
        .focusable(false)
        .visible(false)
        .build()?;

    let overlay = handle.clone();
    let commands = dictation::start(app.clone(), move |on| show_overlay(&overlay, on))?;
    tauri.manage::<Commands>(Mutex::new(commands));
    tauri.manage::<MouseGrabs>(Mutex::default());

    let mut current = app.settings();
    set_shortcuts(&handle, &app, &current.dictation);
    let (h, a) = (handle.clone(), app.clone());
    let mut events = app.events.subscribe();
    tauri::async_runtime::spawn(async move {
        use tokio::sync::broadcast::error::RecvError;
        loop {
            match events.recv().await {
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
            current = new;
        }
    });
    tray(tauri)?;
    Ok(())
}

fn tray(tauri: &tauri::App) -> Result<(), Box<dyn Error>> {
    let fa = sys_locale::get_locale().is_some_and(|l| l.starts_with("fa"));
    let t = |f: &'static str, e: &'static str| if fa { f } else { e };
    let open = MenuItem::with_id(tauri, "open", t("باز کردن حرف‌نویس", "Open Harfnevis"), true, None::<&str>)?;
    let dictate = MenuItem::with_id(tauri, "dictate", t("شروع یا پایان تایپ صوتی", "Start or stop dictation"), true, None::<&str>)?;
    let login = CheckMenuItem::with_id(tauri, "login", t("اجرا با روشن شدن سیستم", "Start with the system"), true, tauri.autolaunch().is_enabled().unwrap_or(false), None::<&str>)?;
    let quit = MenuItem::with_id(tauri, "quit", t("خروج", "Quit"), true, None::<&str>)?;
    let mut builder = TrayIconBuilder::new()
        .tooltip(t("حرف‌نویس", "Harfnevis"))
        .menu(&Menu::with_items(tauri, &[&open, &dictate, &login, &quit])?)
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
            "quit" => app.exit(0),
            _ => {}
        });
    if let Some(icon) = tauri.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(tauri)?;
    Ok(())
}

fn main() {
    let result = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| show_main(app)))
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, Some(vec!["--hidden"])))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .setup(setup)
        .on_window_event(|w, e| {
            // Closing the window keeps the shortcut alive; the tray menu quits.
            if let WindowEvent::CloseRequested { api, .. } = e {
                api.prevent_close();
                let _ = w.hide();
            }
        })
        .run(tauri::generate_context!());
    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
