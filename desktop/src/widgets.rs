//! Pieces the screens share: the timer ring, banners, surfaces, hold-to-confirm, formatting.

use std::f32::consts::TAU;

use clockmanage_core::clock::{self, Ts};
use egui::{Color32, CornerRadius, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2};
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
    let s = Theme::get(ui.ctx()).scheme;
    egui::Frame::new()
        .fill(s.error_container)
        .corner_radius(CornerRadius::same(16))
        .inner_margin(egui::Margin::symmetric(16, 10))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add(Icon::Error.widget(false, s.on_error_container, 20.0));
                ui.add(egui::Label::new(TypeRole::BodyMedium.style().rich(text, s.on_error_container)).wrap());
            });
        });
}

/// A rounded surface (the web UI's `.surface`) with the content inside.
pub fn surface<R>(ui: &mut Ui, fill: Color32, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .fill(fill)
        .corner_radius(CornerRadius::same(28))
        .inner_margin(egui::Margin::same(20))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// A section heading over a group of settings or a card.
pub fn heading(ui: &mut Ui, text: &str) {
    let s = Theme::get(ui.ctx()).scheme;
    ui.label(TypeRole::TitleMedium.style().rich(text, s.on_surface));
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

/// The timer: a ring with a wave on its progress, as on the phone and in the web UI. `frac` in
/// 0..1; `running` makes the wave move.
pub fn ring(ui: &mut Ui, diameter: f32, frac: f32, running: bool, active: Color32, track: Color32) -> Rect {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(diameter), Sense::hover());
    let p = ui.painter_at(rect.expand(8.0));
    let c = rect.center();
    let stroke_w = (diameter * 0.045).clamp(8.0, 16.0);
    let r = diameter / 2.0 - stroke_w;
    let frac = frac.clamp(0.0, 1.0);
    let t = ui.input(|i| i.time) as f32;
    let reduced = Theme::get(ui.ctx()).reduced_motion;
    let phase = if running && !reduced { t * 2.2 } else { 0.0 };
    // The track: the part still to go, after a small gap.
    let start = -TAU / 4.0;
    let gap = if frac > 0.0 && frac < 1.0 { 0.12 } else { 0.0 };
    let end_a = start + TAU * frac;
    let points = |from: f32, to: f32, wave: f32| -> Vec<Pos2> {
        let n = (((to - from).abs() / TAU) * 220.0).ceil().max(2.0) as usize;
        (0..=n)
            .map(|k| {
                let a = from + (to - from) * k as f32 / n as f32;
                let w = if wave > 0.0 { (a * 12.0 - phase).sin() * wave } else { 0.0 };
                Pos2::new(c.x + (r + w) * a.cos(), c.y + (r + w) * a.sin())
            })
            .collect()
    };
    if frac < 1.0 {
        p.add(egui::Shape::line(points(end_a + gap, start + TAU - gap.min(TAU * (1.0 - frac)), 0.0), Stroke::new(stroke_w, track)));
    }
    if frac > 0.0 {
        // The done part waves while the timer runs (Material 3 Expressive's wavy progress).
        let wave = if running { stroke_w * 0.45 } else { 0.0 };
        p.add(egui::Shape::line(points(start, end_a, wave), Stroke::new(stroke_w * 0.8, active)));
    }
    if running && !reduced {
        ui.ctx().request_repaint();
    }
    rect
}

/// Press and hold for `secs` (a start at night, closing a block early): true once it filled.
pub fn hold_button(ui: &mut Ui, id: &str, label: &str, secs: f32, enabled: bool) -> bool {
    let s = Theme::get(ui.ctx()).scheme;
    let id = ui.id().with(("hold", id));
    let resp = button(ui, label, Some(Icon::Check), Style::Filled, Size::M, enabled);
    let pressed = enabled && resp.is_pointer_button_down_on();
    let now = ui.input(|i| i.time);
    let started: Option<f64> = ui.data(|d| d.get_temp(id));
    match (pressed, started) {
        (true, None) => ui.data_mut(|d| {
            d.insert_temp(id, now);
        }),
        (false, Some(_)) => ui.data_mut(|d| {
            d.remove::<f64>(id);
        }),
        _ => (),
    }
    let Some(at) = started.filter(|_| pressed) else { return false };
    let k = ((now - at) as f32 / secs).clamp(0.0, 1.0);
    let r = resp.rect;
    let fill = Rect::from_min_max(r.min, Pos2::new(r.left() + r.width() * k, r.bottom()));
    ui.painter().rect_filled(fill, CornerRadius::same((r.height() / 2.0) as u8), nikgob_md3e::with_opacity(s.on_primary, 0.25));
    ui.ctx().request_repaint();
    if k >= 1.0 {
        ui.data_mut(|d| {
            d.remove::<f64>(id);
        });
        return true;
    }
    false
}

/// A linear progress bar (the plan's total, a block's work).
pub fn bar(ui: &mut Ui, frac: f32, height: f32) {
    let s = Theme::get(ui.ctx()).scheme;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
    let rr = CornerRadius::same((height / 2.0) as u8);
    ui.painter().rect_filled(rect, rr, s.secondary_container);
    let f = frac.clamp(0.0, 1.0);
    if f > 0.0 {
        let fill = Rect::from_min_max(rect.min, Pos2::new(rect.left() + rect.width() * f, rect.bottom()));
        ui.painter().rect_filled(fill, rr, s.primary);
    }
}
