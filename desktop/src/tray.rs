//! The tray item: the day's main action, the window, the mini timer, quit. It lives on its own
//! thread, apart from the windows: it works the same with the main window hidden.

use std::sync::mpsc;
use std::sync::{Arc, Mutex};

use clockmanage_backend::{Shared, TrayView};
use clockmanage_core::i18n::tr;

use crate::host::Bridge;

pub type TrayCell = Arc<Mutex<Option<fastframe_tray::Tray>>>;

/// The tray item, for [`exit`].
static CELL: std::sync::OnceLock<TrayCell> = std::sync::OnceLock::new();

/// End the process with the tray icon removed first: a hard exit leaves a ghost icon behind on
/// Windows until the mouse passes over it.
pub fn exit(code: i32) -> ! {
    if let Some(cell) = CELL.get() {
        drop(cell.lock().unwrap_or_else(|e| e.into_inner()).take());
    }
    std::process::exit(code)
}

const PNG_32: &[u8] = include_bytes!("../../src-tauri/icons/32x32.png");
const PNG_64: &[u8] = include_bytes!("../../src-tauri/icons/64x64.png");

/// The app's icon as RGBA, `size` pixels square (the nearest of the two sizes, scaled).
pub fn icon_rgba(size: usize) -> Vec<u8> {
    let png = if size <= 32 { PNG_32 } else { PNG_64 };
    let img = image::load_from_memory_with_format(png, image::ImageFormat::Png).map(|i| i.to_rgba8());
    match img {
        Ok(img) if img.width() as usize == size => img.into_raw(),
        Ok(img) => image::imageops::resize(&img, size as u32, size as u32, image::imageops::FilterType::Triangle).into_raw(),
        Err(_) => vec![0; size * size * 4],
    }
}

/// Make the tray item and the thread that answers it. `None`: no tray on this desktop (the app
/// runs anyway; a second launch opens the window).
pub fn start(shared_cell: Arc<Mutex<Option<Arc<Shared>>>>, bridge: Arc<Bridge>) -> TrayCell {
    let (tx, rx) = mpsc::channel::<()>();
    let config = fastframe_tray::Config {
        id: "clockmanage",
        title: "ClockManage".into(),
        icon: icon_rgba,
        template_icon: None,
        themed_icon: false,
        menu_on_click: false,
        menu: vec![
            fastframe_tray::MenuItem::action("action", tr("app_start_day")),
            fastframe_tray::MenuItem::Separator,
            fastframe_tray::MenuItem::action("open", tr("app_open")),
            fastframe_tray::MenuItem::action("mini", tr("app_mini_timer")),
            fastframe_tray::MenuItem::Separator,
            fastframe_tray::MenuItem::action("quit", tr("app_quit")),
        ],
    };
    let tray = fastframe_tray::Tray::spawn(config, move || {
        let _ = tx.send(());
    });
    if tray.is_none() {
        log::warn!("no tray on this desktop");
    }
    let cell: TrayCell = Arc::new(Mutex::new(tray));
    let _ = CELL.set(cell.clone());
    let c = cell.clone();
    std::thread::Builder::new()
        .name("tray".into())
        .spawn(move || {
            while rx.recv().is_ok() {
                let events = c.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|t| t.events()).unwrap_or_default();
                let shared = shared_cell.lock().unwrap_or_else(|e| e.into_inner()).clone();
                for e in events {
                    handle(e, shared.as_ref(), &bridge);
                }
            }
        })
        .expect("spawn tray");
    cell
}

fn handle(e: fastframe_tray::Event, shared: Option<&Arc<Shared>>, bridge: &Bridge) {
    use fastframe_tray::Event;
    match e {
        Event::Show | Event::Menu("open") => bridge.ask_show_main(),
        Event::Toggle => bridge.ask_toggle_main(),
        Event::Menu("mini") => bridge.ask_toggle_mini(),
        Event::Menu("action") => {
            if let Some(s) = shared {
                if let Err(err) = clockmanage_backend::app::primary_action(s) {
                    log::warn!("tray action: {err}");
                }
            }
        }
        Event::Menu("quit") => {
            let Some(s) = shared else { exit(0) };
            match s.quit() {
                Ok(()) => exit(0),
                Err(body) => {
                    s.notify(tr("tray_cant_quit"), &body);
                    bridge.ask_show_main();
                }
            }
        }
        Event::Menu(_) => {}
    }
}

/// Set what changed since `prev` (everything without it).
pub fn apply(cell: &TrayCell, prev: Option<&TrayView>, next: &TrayView) {
    let mut g = cell.lock().unwrap_or_else(|e| e.into_inner());
    let Some(t) = g.as_mut() else { return };
    if prev.map(|p| &p.open) != Some(&next.open) {
        t.set_label("open", next.open.clone());
    }
    if prev.map(|p| &p.mini) != Some(&next.mini) {
        t.set_label("mini", next.mini.clone());
    }
    if prev.map(|p| &p.action) != Some(&next.action) {
        t.set_label("action", next.action.clone());
    }
    if prev.map(|p| p.enabled) != Some(next.enabled) {
        t.set_enabled("action", next.enabled);
    }
    if prev.map(|p| &p.quit) != Some(&next.quit) {
        t.set_label("quit", next.quit.clone());
    }
    if prev.map(|p| p.quit_enabled) != Some(next.quit_enabled) {
        t.set_enabled("quit", next.quit_enabled);
    }
    if prev.map(|p| &p.tip) != Some(&next.tip) {
        t.set_tooltip(next.tip.clone());
    }
}
