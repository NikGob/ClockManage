//! ClockManage on egui: the main window, the mini timer, the full-screen card and the tray, on
//! top of the backend that runs the day. The binary only starts it: the code and its tests live
//! in the library, so the tests don't carry the administrator manifest.

mod app;
mod dcomp;
mod host;
mod mini;
mod notify;
mod overlay;
mod passive;
mod perf;
mod photos;
mod screens;
mod shot;
mod titlebar;
mod tray;
mod updater;
mod waiting;
mod widgets;
mod winshape;
mod winstate;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use clockmanage_backend::Paths;

/// The id other launches find this one by.
const INSTANCE: &str = "com.nikgob.clockmanage";

/// `XInitThreads` before any other Xlib call. libX11 before 1.8 (Ubuntu 22.04) is thread-safe
/// only after this, and the updater reads idle time from another thread.
#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
fn init_x11_threads() {
    if let Ok(xlib) = x11_dl::xlib::Xlib::open() {
        unsafe { (xlib.XInitThreads)() };
    }
}

pub fn run() -> eframe::Result {
    // idle.rs calls Xlib from the updater thread: libX11 before 1.8 (Ubuntu 22.04) is thread-safe
    // only after this, and it must come before the window opens its display.
    #[cfg(target_os = "linux")]
    init_x11_threads();
    #[cfg(target_os = "linux")]
    if let Some(code) = clockmanage_backend::blocker::helper_main() {
        std::process::exit(code);
    }
    if std::env::args().any(|a| a == "--cleanup") {
        clockmanage_backend::cleanup();
        return Ok(());
    }
    // The watchdog task relaunches us every few minutes with --background: then nothing shows.
    let background = std::env::args().any(|a| a == "--background");
    // `--demo <folder>`: a preview on its own data for development, next to the real app.
    let demo = demo_dir();

    let bridge = Arc::new(host::Bridge::default());
    if !shot::offscreen() {
        passive::init(bridge.clone());
    }
    let asked = Arc::new(AtomicBool::new(false));
    // Each preview folder is an app of its own: previews run side by side.
    let slot_id = match &demo {
        Some(dir) => {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            dir.hash(&mut h);
            format!("{INSTANCE}.demo.{:x}", h.finish())
        }
        None => INSTANCE.to_owned(),
    };
    let slot = fastframe_instance::Slot::new(&slot_id);
    let _guard = {
        let (b, asked) = (bridge.clone(), asked.clone());
        match slot.claim(if background { "background" } else { "show" }, move |request| {
            if request == "show" {
                asked.store(true, Ordering::Relaxed);
                b.ask_show_main();
            }
            Some("ok".to_owned())
        }) {
            fastframe_instance::Claim::First(guard) => guard,
            other => {
                log::info!("ClockManage is already running: {other:?}");
                return Ok(());
            }
        }
    };

    let shared_cell = Arc::new(Mutex::new(None));
    let tray = if demo.is_some() { Arc::default() } else { tray::start(shared_cell.clone(), bridge.clone()) };
    let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(std::path::Path::to_path_buf));
    let paths = Paths {
        data: demo.clone().unwrap_or_else(clockmanage_backend::data_dir),
        apk: exe_dir.map(|d| d.join("resources").join("android")),
        demo: demo.is_some(),
    };
    winstate::init((demo.is_none() && !shot::offscreen()).then(|| paths.data.join("window.json")));
    let host = host::EguiHost { bridge: bridge.clone(), tray, demo: demo.is_some() };
    let updates = updater::EguiUpdater::default();
    let shared = clockmanage_backend::start(paths, Box::new(host), Box::new(updates.clone()));
    bridge.set_shared(shared.clone());
    *shared_cell.lock().unwrap_or_else(|e| e.into_inner()) = Some(shared.clone());
    if !shot::offscreen() {
        waiting::init(bridge.clone(), shared.clone());
        let start_mini = demo.is_none() && winstate::get().mini_open;
        mini::init(bridge.clone(), shared.clone(), start_mini);
    }
    if demo.is_none() {
        updater::spawn(updates, shared.clone());
    }
    let shot = demo.as_ref().and_then(|_| shot::Shot::from_args());
    shared.host.state(&shared.snapshot());

    let icon = egui::IconData { rgba: tray::icon_rgba(64), width: 64, height: 64 };
    let hidden = background && !asked.load(Ordering::Relaxed);
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("ClockManage")
            .with_app_id("com.nikgob.clockmanage")
            .with_icon(Arc::new(icon))
            // 800 tall by default, or the user's last remembered window size.
            .with_inner_size(shot::window_size().or_else(winstate::saved_main_size).unwrap_or([1080.0, 800.0]))
            .with_min_inner_size([420.0, 560.0])
            .with_visible(!hidden)
            // The mini timer and the card are see-through: the windows share one GL setup, and
            // only a see-through root gets one with alpha (else they come out black).
            .with_transparent(true),
        ..Default::default()
    };
    if shot::offscreen() {
        options.viewport = options.viewport.with_position(shot::OFFSCREEN).with_active(false).with_taskbar(false);
    } else if !hidden {
        // In the middle of the primary screen.
        options.centered = true;
    } else {
        // eframe shows the window after its first frame whatever it was built with: off the
        // screen and off the taskbar, it isn't seen before the app hides it on frame 1.
        options.viewport = options.viewport.with_position(app::PARKED).with_active(false).with_taskbar(false);
    }
    eframe::run_native(
        "ClockManage",
        options,
        Box::new(move |cc| {
            let mut fonts = egui::FontDefinitions::default();
            prepare_fonts(&mut fonts);
            cc.egui_ctx.set_fonts(fonts);
            nikgob_md3e::icons::install(&cc.egui_ctx);
            cc.egui_ctx.all_styles_mut(|style| text_rendering().apply_to_visuals(&mut style.visuals));
            Ok(Box::new(app::App::new(cc, shared, bridge, hidden, shot)))
        }),
    )
}

/// The desktop's hinting and coverage, read once. `detect` blocks briefly on Linux.
pub(crate) fn text_rendering() -> &'static fastframe_text::TextRendering {
    static RENDERING: std::sync::LazyLock<fastframe_text::TextRendering> = std::sync::LazyLock::new(fastframe_text::detect);
    &RENDERING
}

/// Interface fonts, then the desktop's rendering. Display faces (the timer) are not hinted:
/// a grid fit at 76 px snaps stems and the digits come out crunchy.
pub(crate) fn prepare_fonts(defs: &mut egui::FontDefinitions) {
    nikgob_md3e::typography::install_fonts(defs);
    text_rendering().apply_to(defs);
    for (name, data) in defs.font_data.iter_mut() {
        if name.starts_with("ui-d-") {
            std::sync::Arc::make_mut(data).tweak.hinting = Some(false);
        }
    }
}

/// `--demo <folder>`: the data folder of a preview. A new one starts without the autolock, the
/// servers and autostart, so nothing in it waits for the system.
fn demo_dir() -> Option<std::path::PathBuf> {
    let mut args = std::env::args().skip_while(|a| a != "--demo").skip(1);
    let dir = std::path::PathBuf::from(args.next()?);
    let file = dir.join("config.json");
    if !file.exists() {
        let mut cfg = clockmanage_core::Config::default();
        cfg.autostart = false;
        cfg.mcp_enabled = false;
        cfg.phone.enabled = false;
        cfg.auto_update = false;
        cfg.ask_time_zone = false;
        // Quiet: no sounds from a preview.
        cfg.sound = false;
        // Every day a full study day: the preview always has a plan to show.
        cfg.week = [clockmanage_core::config::DayKind::Full; 7];
        for k in clockmanage_core::config::DayKind::ALL {
            cfg.profiles.get_mut(k).autolock = false;
        }
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(&file, serde_json::to_string_pretty(&cfg).unwrap_or_default());
    }
    Some(dir)
}
