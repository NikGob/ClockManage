//! The window's title bar in the interface colours (Windows 11), so the window reads as one
//! surface. The caption stays the system's own: drag, snap layouts, resize edges.

use clockmanage_core::config::ThemeMode;
use egui::{Color32, Context, SystemTheme, ViewportCommand};

#[derive(Default)]
pub struct TitleBar {
    applied: Option<(Color32, Color32, Option<bool>)>,
}

/// The caption buttons follow the app's theme when it forces one, the system's otherwise.
fn caption_theme(mode: ThemeMode) -> Option<bool> {
    match mode {
        ThemeMode::Dark => Some(true),
        ThemeMode::Light => Some(false),
        ThemeMode::System => None,
    }
}

impl TitleBar {
    /// Once per frame, after this frame's theme is installed.
    pub fn sync(&mut self, ctx: &Context, frame: &eframe::Frame, mode: ThemeMode) {
        let theme = nikgob_md3e::Theme::get(ctx);
        let want = (theme.scheme.surface, theme.scheme.on_surface, caption_theme(mode));
        if self.applied == Some(want) {
            return;
        }
        if self.applied.is_none_or(|a| a.2 != want.2) {
            ctx.send_viewport_cmd(ViewportCommand::SetTheme(match want.2 {
                Some(true) => SystemTheme::Dark,
                Some(false) => SystemTheme::Light,
                None => SystemTheme::SystemDefault,
            }));
        }
        if paint(frame, want.0, want.1) {
            self.applied = Some(want);
        }
    }
}

#[cfg(windows)]
fn paint(frame: &eframe::Frame, bg: Color32, fg: Color32) -> bool {
    use winit::platform::windows::{Color, WindowExtWindows};
    let Some(window) = frame.winit_window() else { return false };
    let c = |c: Color32| Color::from_rgb(c.r(), c.g(), c.b());
    window.set_title_background_color(Some(c(bg)));
    window.set_title_text_color(c(fg));
    true
}

#[cfg(not(windows))]
fn paint(_frame: &eframe::Frame, _bg: Color32, _fg: Color32) -> bool {
    true
}
