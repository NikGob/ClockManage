#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod blocker;
#[cfg(target_os = "linux")]
mod idle;
mod iphone;
mod mcp_server;
mod meals;
mod phone_server;
mod sound;
mod store;
mod system;
mod updater;
mod windows;

use std::sync::{Arc, Mutex};

use clockmanage_core::clock;
use tauri::{Emitter, Manager};

/// `clockmanage.exe --cleanup` (run by the uninstaller): undo everything we put into the
/// system — hosts section, browser policies, launch-guard redirects, scheduled tasks — and exit.
fn cleanup() {
    let dir = std::env::var_os("APPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_default()
        .join("com.nikgob.clockmanage");
    let mut b = blocker::Blocker::new(dir.join("blocker.json"));
    b.sync(None, true, false);
    b.sync_launch_guard(None, false);
    // Belt and braces: also every app from the saved block list.
    blocker::clear_guard_redirects(&store::Store::new(dir.clone()).load_config().blocklist.apps);
    let _ = std::fs::remove_file(dir.join("guard.beat"));
    let _ = system::set_autostart(false);
    system::remove_phone_firewall();
}

fn main() {
    // idle.rs calls Xlib from the updater thread: libX11 before 1.8 (Ubuntu 22.04) is thread-safe
    // only after this, and it must come before GTK opens its display.
    #[cfg(target_os = "linux")]
    if let Ok(xlib) = x11_dl::xlib::Xlib::open() {
        unsafe { (xlib.XInitThreads)() };
    }
    #[cfg(target_os = "linux")]
    if let Some(code) = blocker::helper_main() {
        std::process::exit(code);
    }
    if std::env::args().any(|a| a == "--cleanup") {
        cleanup();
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
            let dir = handle.path().app_data_dir().expect("app data dir");
            let store = store::Store::new(dir.clone());
            // A first run fills the defaults (plan names, the phrase) in the Windows language.
            clockmanage_core::i18n::set(system::ui_lang());
            let (mut cfg, first_run) = store.load_config_or_new();
            if first_run {
                cfg.tz_offset_min = system::utc_offset_min();
                cfg.ask_time_zone = true;
            }
            system::apply_lang(&cfg);
            let before_lang = cfg.clone();
            cfg.follow_lang();
            if cfg.mcp_port == 0 {
                cfg.mcp_port = mcp_server::random_port();
            }
            store.save_config(&cfg);
            let now = clock::now_ts();
            let mut day = app::load_today(&store, &cfg, now);
            // Today's plan, still the untouched template, takes the defaults' new names too.
            if day.started_at.is_none() && day.plan == before_lang.profile(day.kind).plan {
                let plan = cfg.profile(day.kind).plan.clone();
                let _ = day.set_plan(now, plan, false);
            }
            store.save_day(&day);
            if cfg.drop_overrides_through(day.date) | cfg.apply_autolock_next(day.date) {
                store.save_config(&cfg);
            }
            let autostart = cfg.autostart;
            let (mcp_enabled, mcp_port) = (cfg.mcp_enabled, cfg.mcp_port);
            let phone_theme = store::read_json(&store.dir.join("phone-theme.json"));
            let blocker = blocker::Blocker::new(dir.join("blocker.json"));

            let shared = Arc::new(app::Shared {
                inner: Mutex::new(app::Inner {
                    cfg,
                    day,
                    force_emit: true,
                    last_emit_sec: 0,
                    last_save: now,
                    last_kill_note: 0,
                    resync: false,
                }),
                store,
                blocker_status: Mutex::new(blocker.status()),
                blocker: Mutex::new(blocker),
                mcp: mcp_server::McpServer::default(),
                phone: phone_server::PhoneServer::default(),
                updates: updater::Updates::default(),
                app: handle.clone(),
                admin: system::is_admin(),
                overlay: Mutex::new(None),
                tray: Mutex::new(None),
                overlay_rect: Mutex::new(None),
                finish_token: Mutex::new(None),
                apk_dir: handle.path().resource_dir().ok().map(|d| d.join("resources").join("android")),
                meals: Mutex::new(Default::default()),
                iphone: Mutex::new(Default::default()),
                phone_theme: Mutex::new(phone_theme),
            });
            tauri_app.manage(shared.clone());

            let port = shared.mcp.start(shared.clone(), mcp_enabled, mcp_port);
            if port != mcp_port {
                let mut g = shared.lock();
                g.cfg.mcp_port = port;
                shared.store.save_config(&g.cfg);
            }

            let cfg = shared.lock().cfg.clone();
            shared.phone.start(shared.clone(), &cfg);

            // Some Linux desktops have no tray: the app runs anyway, a second launch opens it.
            if let Err(e) = windows::build_tray(&handle, shared.clone()) {
                eprintln!("tray: {e}");
            }
            windows::install_close_handlers(&handle);
            std::thread::spawn(move || {
                sound::warm_up();
                if let Err(e) = system::set_autostart(autostart) {
                    eprintln!("{e}");
                }
            });
            app::spawn_ticker(shared.clone());
            meals::wake(&shared);
            iphone::wake(&shared);
            updater::spawn(shared.clone());

            if !background {
                windows::show_main(&handle);
            }
            let _ = handle.emit("state", shared.snapshot());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app::get_state,
            app::get_config,
            app::save_config,
            app::regenerate_port,
            app::start_day,
            app::set_day_kind,
            app::extend_day_end,
            app::pause,
            app::resume,
            app::start_next,
            app::primary,
            app::start_single,
            app::stop_single,
            app::set_plan,
            app::set_day_end,
            app::emergency,
            app::autolock_later,
            app::autolock_cancel,
            app::end_access,
            app::list_days,
            app::day_stats,
            app::export_log,
            app::open_data_dir,
            app::test_sound,
            app::preview_overlay,
            app::get_overlay,
            app::hide_overlay,
            app::show_main,
            app::toggle_mini,
            app::style_titlebar,
            app::restart_firefox,
            app::phone_pin,
            app::phone_forget,
            app::finish_block,
            app::undo_skip,
            app::set_block_note,
            app::start_segments,
            app::end_segment,
            app::open_segment_access,
            app::lay_down,
            app::set_segment_mode,
            app::drop_queued,
            app::week_stats,
            meals::meals_state,
            meals::meals_pick_now,
            meals::meals_geocode,
            meals::open_url,
            iphone::iphone_state,
            iphone::iphone_pair,
            iphone::iphone_unpair,
            app::set_phone_theme,
            app::check_update,
            app::install_update,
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
