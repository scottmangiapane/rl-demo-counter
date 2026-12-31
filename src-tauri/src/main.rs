#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod config;
mod game;
mod launchers;
mod overlay;
mod startup;
mod state;
mod stats_api;
mod store;
mod tracker;
mod window;

use state::Shared;
use std::{fs, thread};
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    webview::PageLoadEvent,
    AppHandle, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_window_state::{AppHandleExt, StateFlags};

/// What the settings window keeps between runs.
const REMEMBERED: StateFlags = StateFlags::SIZE.union(StateFlags::POSITION).union(StateFlags::MAXIMIZED);
/// Passed when Windows starts the app at sign-in, to stay in the tray.
const HIDDEN: &str = "--hidden";

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| show_settings(app)))
        .plugin(tauri_plugin_autostart::init(Default::default(), Some(vec![HIDDEN])))
        .plugin(
            tauri_plugin_window_state::Builder::new().with_state_flags(REMEMBERED).with_denylist(&["overlay"]).build(),
        )
        .invoke_handler(tauri::generate_handler![
            commands::get_state,
            commands::older_matches,
            commands::set_total,
            commands::set_settings,
            commands::set_player,
            commands::set_counted
        ])
        .setup(|app| {
            let dir = match std::env::var_os("RL_DEMO_DATA") {
                Some(dir) => dir.into(),
                None => app.path().app_data_dir()?,
            };
            fs::create_dir_all(&dir)?;
            let shared = Shared::open(dir);
            let (setup_done, start_at_login) = {
                let core = shared.lock();
                (core.setup_done, core.settings.start_at_login)
            };
            if setup_done && start_at_login {
                startup::restore(app.handle());
            }
            let show = !setup_done || !std::env::args().any(|a| a == HIDDEN);
            app.manage(shared.clone());
            build_settings(app, show)?;
            overlay::build(app)?;
            build_tray(app)?;
            let handle = app.handle().clone();
            let api = shared.clone();
            thread::spawn(move || stats_api::run(api));
            thread::spawn(move || overlay::run(handle, shared));
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("app runs");
}

fn build_settings(app: &tauri::App, show: bool) -> tauri::Result<()> {
    let settings = WebviewWindowBuilder::new(app, "settings", WebviewUrl::App("settings.html".into()))
        .title("RL Demo Counter")
        .inner_size(420.0, 730.0)
        .min_inner_size(360.0, 480.0)
        .center()
        .visible(false)
        // Shown once drawn, so it doesn't open as a blank white box.
        .on_page_load(move |window, load| {
            if show && load.event() == PageLoadEvent::Finished {
                let _ = window.show();
                let _ = window.set_focus();
            }
        })
        .build()?;
    window::set_large_icon(settings.hwnd()?.0);
    let window = settings.clone();
    settings.on_window_event(move |event| {
        if let WindowEvent::CloseRequested { api, .. } = event {
            // Counting continues in the tray.
            api.prevent_close();
            let _ = window.app_handle().save_window_state(REMEMBERED);
            let _ = window.hide();
        }
    });
    Ok(())
}

fn show_settings(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("settings") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

fn build_tray(app: &tauri::App) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit (stops counting)", true, None::<&str>)?;
    TrayIconBuilder::new()
        .icon(app.default_window_icon().expect("bundled icon").clone())
        .tooltip("RL Demo Counter")
        .menu(&Menu::with_items(app, &[&open, &quit])?)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => show_settings(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                show_settings(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}
