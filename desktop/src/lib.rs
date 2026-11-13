//! ClockManage on egui: the main window, the mini timer, the full-screen card and the tray, on
//! top of the backend that runs the day. The binary only starts it: the code and its tests live
//! in the library, so the tests don't carry the administrator manifest.

mod app;
mod host;
mod mini;
mod notify;
mod overlay;
mod photos;
mod screens;
mod titlebar;
mod tray;
mod updater;
mod widgets;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use clockmanage_backend::Paths;

/// The id other launches find this one by.
const INSTANCE: &str = "com.nikgob.clockmanage";

pub fn run() -> eframe::Result {
    // idle.rs calls Xlib from the updater thread: libX11 before 1.8 (Ubuntu 22.04) is thread-safe
    // only after this, and it must come before the window opens its display.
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
        return Ok(());
    }
    // The watchdog task relaunches us every few minutes with --background: then nothing shows.
    let background = std::env::args().any(|a| a == "--background");

    let bridge = Arc::new(host::Bridge::default());
    let asked = Arc::new(AtomicBool::new(false));
    let slot = fastframe_instance::Slot::new(INSTANCE);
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
    let tray = tray::start(shared_cell.clone(), bridge.clone());
    let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(std::path::Path::to_path_buf));
    let paths = Paths { data: clockmanage_backend::data_dir(), apk: exe_dir.map(|d| d.join("resources").join("android")) };
    let host = host::EguiHost { bridge: bridge.clone(), tray };
    let updates = updater::EguiUpdater::default();
    let shared = clockmanage_backend::start(paths, Box::new(host), Box::new(updates.clone()));
    *shared_cell.lock().unwrap_or_else(|e| e.into_inner()) = Some(shared.clone());
    updater::spawn(updates, shared.clone());
    shared.host.state(&shared.snapshot());

    let icon = egui::IconData { rgba: tray::icon_rgba(64), width: 64, height: 64 };
    let hidden = background && !asked.load(Ordering::Relaxed);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("ClockManage")
            .with_app_id("com.nikgob.clockmanage")
            .with_icon(Arc::new(icon))
            .with_inner_size([1180.0, 780.0])
            .with_min_inner_size([420.0, 560.0])
            .with_visible(!hidden),
        ..Default::default()
    };
    eframe::run_native(
        "ClockManage",
        options,
        Box::new(move |cc| {
            let mut fonts = egui::FontDefinitions::default();
            nikgob_md3e::typography::install_fonts(&mut fonts);
            cc.egui_ctx.set_fonts(fonts);
            nikgob_md3e::icons::install(&cc.egui_ctx);
            Ok(Box::new(app::App::new(cc, shared, bridge, hidden)))
        }),
    )
}
