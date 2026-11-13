//! The block screen's hero: a padlock that clicks shut when the lock goes on, what the lock
//! does now, and the emergency accesses of the day.

use clockmanage_core::i18n::tr;
use clockmanage_core::view::View;
use egui::{Color32, CornerRadius, Pos2, Rect, Stroke, StrokeKind, Ui, Vec2};
use nikgob_md3e::{with_opacity, Theme, TypeRole};

use crate::app::Ctx;
use crate::widgets;

/// Where the countdown goes in the hero's line (replaced every frame).
pub const LEFT: &str = "\u{1}";

/// Squash of the body when the lock clicks shut: (time 0..1, scale x, scale y).
const CLICK: [(f32, f32, f32); 4] = [(0.0, 1.0, 1.0), (0.35, 1.08, 0.9), (0.7, 0.97, 1.03), (1.0, 1.0, 1.0)];
const CLICK_DELAY: f64 = 0.18;
const CLICK_SECS: f64 = 0.46;
const HALO_SECS: f64 = 0.7;
const TEXT_SECS: f64 = 0.32;

#[derive(Default)]
pub struct Hero {
    /// The hero was drawn before: the first look doesn't animate.
    seen: bool,
    was_on: bool,
    /// When the lock last went on while the screen was up.
    click_at: Option<f64>,
    /// The text as last drawn (the countdown left out), and when it changed.
    key: String,
    text_at: Option<f64>,
}

impl Hero {
    pub fn show(&mut self, ui: &mut Ui, c: &Ctx<'_>, v: &View) {
        let theme = Theme::get(ui.ctx());
        let s = theme.scheme;
        let reduced = theme.reduced_motion;
        let now = ui.input(|i| i.time);
        let lk = &v.lock;
        let (on, h, p) = super::hero_text(v, c);
        let (bg, fg) = if on {
            (s.primary_container, s.on_primary_container)
        } else if lk.base {
            (s.error_container, s.on_error_container)
        } else {
            (s.surface_container, s.on_surface)
        };
        if self.seen && on && !self.was_on && !reduced {
            self.click_at = Some(now);
        }
        self.was_on = on;
        let key = format!("{h}\n{p}\n{}", v.emergency_count);
        if key != self.key {
            if self.seen && !reduced {
                self.text_at = Some(now);
            }
            self.key = key;
        }
        self.seen = true;

        egui::Frame::new().fill(bg).corner_radius(CornerRadius::same(28)).inner_margin(egui::Margin::same(24)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 20.0;
                self.art(ui, on, bg, fg, reduced, now);
                ui.vertical(|ui| {
                    // A new text slides in; the countdown alone doesn't move it.
                    if let Some(at) = self.text_at {
                        let k = ((now - at) / TEXT_SECS).clamp(0.0, 1.0) as f32;
                        if k >= 1.0 {
                            self.text_at = None;
                        } else {
                            ui.multiply_opacity(1.0 - (1.0 - k).powi(3));
                            ui.ctx().request_repaint();
                        }
                    }
                    widgets::text(ui, TypeRole::HeadlineMedium, h, fg);
                    if !p.is_empty() {
                        ui.add_space(4.0);
                        widgets::text(ui, TypeRole::BodyLarge, &p.replace(LEFT, &super::left(v)), with_opacity(fg, 0.85));
                    }
                    if v.emergency_count > 0 {
                        ui.add_space(4.0);
                        widgets::text(ui, TypeRole::BodyMedium, &format!("{} {}", tr("blocking_emergency_accesses_today"), v.emergency_count), fg);
                    }
                });
            });
        });
    }

    /// The padlock in its rounded square (a circle while locked); the shackle swings open.
    fn art(&mut self, ui: &mut Ui, on: bool, bg: Color32, fg: Color32, reduced: bool, now: f64) {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(72.0), egui::Sense::hover());
        let ctx = ui.ctx().clone();
        let id = ui.id().with("cm-padlock");
        let secs = if reduced { 0.0 } else { 0.3 };
        let shut = ctx.animate_bool_with_time(id, on, secs);
        let p = ui.painter();

        // The halo: a ring that spreads out and fades as the lock clicks.
        let (mut squash, mut halo) = ((1.0, 1.0), None);
        if let Some(at) = self.click_at {
            let t = now - at - CLICK_DELAY;
            if t > HALO_SECS.max(CLICK_SECS) {
                self.click_at = None;
            } else {
                ctx.request_repaint();
                if t >= 0.0 {
                    squash = click_scale((t / CLICK_SECS).min(1.0) as f32);
                    halo = Some((t / HALO_SECS).min(1.0) as f32);
                }
            }
        }
        let radius = 24.0 + 12.0 * shut;
        let cr = CornerRadius::same(radius as u8);
        if let Some(k) = halo {
            let e = 1.0 - (1.0 - k).powi(3);
            let spread = 18.0 * e;
            if spread > 0.5 {
                let ring = CornerRadius::same((radius + spread / 2.0) as u8);
                p.rect_stroke(rect.expand(spread / 2.0), ring, Stroke::new(spread, with_opacity(fg, 0.35 * (1.0 - e))), StrokeKind::Middle);
            }
        }
        p.rect_filled(rect, cr, with_opacity(fg, 0.10));

        // The 48-unit drawing, 44 px wide, in the middle.
        let scale = 44.0 / 48.0;
        let origin = rect.center() - Vec2::splat(22.0);
        let at = |x: f32, y: f32| origin + Vec2::new(x, y) * scale;

        // The shackle: up and turned when open, about its right foot.
        let open = 1.0 - shut;
        let (sin, cos) = (32f32.to_radians() * open).sin_cos();
        let shackle = |x: f32, y: f32| {
            let (dx, dy) = (x - 32.0, y - 22.0);
            at(32.0 + dx * cos - dy * sin, 22.0 - 5.0 * open + dx * sin + dy * cos)
        };
        let mut pts: Vec<Pos2> = vec![shackle(16.0, 22.0), shackle(16.0, 15.5)];
        let n = 24;
        for k in 0..=n {
            let a = std::f32::consts::PI * (1.0 + k as f32 / n as f32);
            pts.push(shackle(24.0 + 8.0 * a.cos(), 15.5 + 8.0 * a.sin()));
        }
        pts.push(shackle(32.0, 22.0));
        let w = 4.5 * scale;
        for end in [pts[0], pts[pts.len() - 1]] {
            p.circle_filled(end, w / 2.0, fg);
        }
        p.add(egui::Shape::line(pts, Stroke::new(w, fg)));

        // The body, squashed from its bottom when it clicks.
        let (sx, sy) = squash;
        let body = |x: f32, y: f32| at(24.0 + (x - 24.0) * sx, 42.0 + (y - 42.0) * sy);
        let r = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_min_max(body(x0, y0), body(x1, y1));
        p.rect_filled(r(9.0, 21.0, 39.0, 42.0), CornerRadius::same((7.0 * scale) as u8), fg);
        p.circle_filled(body(24.0, 30.5), 3.0 * scale * sx.min(sy), bg);
        p.rect_filled(r(22.5, 31.0, 25.5, 36.5), CornerRadius::same((1.5 * scale) as u8), bg);
    }
}

/// The body's (x, y) scale `k` (0..1) into the click.
fn click_scale(k: f32) -> (f32, f32) {
    for w in CLICK.windows(2) {
        let ((t0, x0, y0), (t1, x1, y1)) = (w[0], w[1]);
        if k <= t1 {
            let f = if t1 > t0 { (k - t0) / (t1 - t0) } else { 1.0 };
            return (x0 + (x1 - x0) * f, y0 + (y1 - y0) * f);
        }
    }
    (1.0, 1.0)
}
