#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod updater;
mod windows;

use std::sync::{Arc, Mutex};

use clockmanage_backend::Paths;
use tauri::Manager;

fn main() {
    // idle.rs calls Xlib from the updater thread: libX11 before 1.8 (Ubuntu 22.04) is thread-safe
    // only after this, and it must come before GTK opens its display.
    #[cfg(target_os = "linux")]
    if let Ok(xlib) = x11_dl::xlib::Xlib::open() {
        unsafe { (xlib.XInitThreads)() };
    }
    #[cfg(target_os = "linux")]
    if let Some(code) = clockmanage_backend::blocker::helper_main() {
        std::process::exit(code);
    }
    if std::env::args().any(|a| a == "--cleanup") {
        clockmanage_backend::cleanup();
        return;
    }
    let background = std::env::args().any(|a| a == "--background");

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            // The watchdog task relaunches us every few minutes with --background: ignore it.
            if !args.iter().any(|a| a == "--background") {
                windows::show_main(app);
            }
        }))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(move |tauri_app| {
            let handle = tauri_app.handle().clone();
            let paths = Paths {
                data: handle.path().app_data_dir().expect("app data dir"),
                apk: handle.path().resource_dir().ok().map(|d| d.join("resources").join("android")),
                demo: false,
            };
            let tray = Arc::new(Mutex::new(None));
            let updates = updater::TauriUpdater::new(handle.clone());
            let host = windows::TauriHost::new(handle.clone(), tray.clone());
            let shared = clockmanage_backend::start(paths, Box::new(host), Box::new(updates.clone()));
            tauri_app.manage(shared.clone());

            // Some Linux desktops have no tray: the app runs anyway, a second launch opens it.
            if let Err(e) = windows::build_tray(&handle, shared.clone(), &tray) {
                eprintln!("tray: {e}");
            }
            windows::install_close_handlers(&handle);
            updater::spawn(updates, shared.clone());

            if !background {
                windows::show_main(&handle);
            }
            shared.host.state(&shared.snapshot());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_state,
            commands::get_config,
            commands::get_default_sites,
            commands::save_config,
            commands::start_day,
            commands::set_day_kind,
            commands::extend_day_end,
            commands::pause,
            commands::resume,
            commands::start_next,
            commands::primary,
            commands::start_single,
            commands::stop_single,
            commands::set_plan,
            commands::set_day_end,
            commands::emergency,
            commands::autolock_later,
            commands::autolock_cancel,
            commands::end_access,
            commands::list_days,
            commands::day_stats,
            commands::export_log,
            commands::open_data_dir,
            commands::test_sound,
            commands::preview_overlay,
            commands::get_overlay,
            commands::hide_overlay,
            commands::show_main,
            commands::toggle_mini,
            commands::style_titlebar,
            commands::restart_firefox,
            commands::phone_pin,
            commands::phone_forget,
            commands::finish_block,
            commands::undo_skip,
            commands::set_block_note,
            commands::start_segments,
            commands::end_segment,
            commands::back_start,
            commands::set_segment_minutes,
            commands::extend_ended,
            commands::extend_break,
            commands::lay_down,
            commands::set_segment_mode,
            commands::drop_queued,
            commands::week_stats,
            commands::ai_state,
            commands::ai_set_key,
            commands::meals_state,
            commands::meals_new_list,
            commands::meals_mark,
            commands::meals_another,
            commands::meals_refresh,
            commands::meals_geocode,
            commands::open_url,
            commands::iphone_state,
            commands::iphone_pair,
            commands::iphone_unpair,
            commands::set_phone_theme,
            commands::check_update,
            commands::install_update,
        ])
        .build(tauri::generate_context!())
        .expect("error while building ClockManage")
        .run(|_app, event| {
            // Keep running in the tray when every window is hidden.
            if let tauri::RunEvent::ExitRequested { api, code, .. } = event {
                if code.is_none() {
                    api.prevent_exit();
                }
            }
        });
}
