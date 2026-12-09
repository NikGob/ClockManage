//! Pieces the screens share: banners, buttons, text, formatting, the hand-drawn doodles.

pub mod doodle;
mod warm;

pub use warm::GlyphWarm;

use clockmanage_core::clock::{self, Ts};
use egui::{Color32, CornerRadius, Response, Ui};
use nikgob_md3e::components::{Button, Size, Style};
use nikgob_md3e::{Icon, Theme, TypeRole};

/// "25:00", "1:05:00" (rounded up: the last second shows 00:01, not 00:00).
pub fn mmss(ms: i64) -> String {
    let s = (ms.max(0) + 999) / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

/// "1 h 5 min" in the interface language.
pub fn dur(ms: i64) -> String {
    clockmanage_backend::app::fmt_dur(ms)
}

/// A timestamp as "13:45" on the configured clock.
pub fn hm(ts: Ts, tz: i32) -> String {
    clock::hm(ts, tz)
}

/// A decimal in the interface language: "1,5" in Russian, "1.5" in English.
pub fn dec(x: f64, digits: usize) -> String {
    let t = format!("{x:.digits$}");
    let t = if t.contains('.') { t.trim_end_matches('0').trim_end_matches('.').to_owned() } else { t };
    if clockmanage_core::i18n::get() == clockmanage_core::i18n::Lang::Ru { t.replace('.', ",") } else { t }
}

/// A strip with a warning icon: the problems the user must know about.
pub fn banner(ui: &mut Ui, text: &str) {
    banner_action(ui, text, None, false);
}

/// Like [`banner`], with an optional right-aligned action button (`tonal`: softer tertiary tone
/// for advisory warnings such as an unmanaged browser). Returns `true` when the button is clicked.
pub fn banner_action(ui: &mut Ui, text: &str, action: Option<&str>, tonal: bool) -> bool {
    let s = Theme::get(ui.ctx()).scheme;
    let (bg, fg) = if tonal {
        (s.tertiary_container, s.on_tertiary_container)
    } else {
        (s.error_container, s.on_error_container)
    };
    let mut clicked = false;
    egui::Frame::new()
        .fill(bg)
        .corner_radius(CornerRadius::same(16))
        .inner_margin(egui::Margin::symmetric(16, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                ui.add(Icon::Warning.widget(false, fg, 24.0));
                if let Some(label) = action {
                    let btn_w = 180.0_f32.min(ui.available_width() * 0.4);
                    let text_w = (ui.available_width() - btn_w - 12.0).max(80.0);
                    ui.add_sized([text_w, 0.0], egui::Label::new(TypeRole::BodyMedium.style().rich_para(text, fg)).wrap());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        clicked = ui.add(Button::new(label).icon(Icon::Block).style(Style::Tonal).size(Size::S).id_salt(("cm-banner-act", label))).clicked();
                    });
                } else {
                    ui.add(egui::Label::new(TypeRole::BodyMedium.style().rich_para(text, fg)).wrap());
                }
            });
        });
    clicked
}

/// Asks for the next frame `secs` from now. egui pulls every delayed repaint in by a frame's
/// time (so it doesn't overshoot), which turns 16 ms into "right away" and 33 ms into 60 fps;
/// this hands that frame back, so 1/30 s really is 30 fps.
pub fn repaint_in(ctx: &egui::Context, secs: f64) {
    let dt = f64::from(ctx.input(|i| i.predicted_dt));
    ctx.request_repaint_after(std::time::Duration::from_secs_f64(secs.max(0.0) + dt));
}

/// Endless decorations (the ring's wave, a resting doodle's float, a breathing card) move only
/// while the window has the focus and shows, like the web's `.still`: a window left open behind
/// others kept the GPU busy all day.
pub fn awake(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.viewport().focused.unwrap_or(true) && i.viewport().minimized != Some(true))
}

/// Body text in a role and a colour, wrapped.
pub fn text(ui: &mut Ui, role: TypeRole, text: &str, color: Color32) -> Response {
    ui.add(egui::Label::new(role.style().rich(text, color)).wrap())
}

/// Muted supporting text.
pub fn muted(ui: &mut Ui, t: &str) -> Response {
    let s = Theme::get(ui.ctx()).scheme;
    text(ui, TypeRole::BodyMedium, t, s.on_surface_variant)
}

/// A button: label, icon, style, size; disabled when `enabled` is false.
pub fn button(ui: &mut Ui, label: &str, icon: Option<Icon>, style: Style, size: Size, enabled: bool) -> Response {
    let mut b = Button::new(label).style(style).size(size).enabled(enabled);
    if let Some(i) = icon {
        b = b.icon(i);
    }
    ui.add(b)
}

