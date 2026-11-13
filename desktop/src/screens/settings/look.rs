//! "Оформление": the main colour (a few swatches or any colour), light or dark, how colourful,
//! and the contrast mini timer.

use clockmanage_core::config::{SchemeVariant, ThemeMode};
use clockmanage_core::i18n::tr;
use clockmanage_core::Config;
use egui::{vec2, Color32, CornerRadius, Rect, Sense, Stroke, Ui};
use nikgob_md3e::components::anim;
use nikgob_md3e::{Icon, Theme, TypeRole};

use super::{item, row, section, segmented, switch, tip, Settings};
use crate::app::Ctx;

const SWATCHES: [&str; 7] = ["#2E7D32", "#00796B", "#1565C0", "#5E35B1", "#C2185B", "#E65100", "#6D4C41"];

fn swatch_name(i: usize) -> &'static str {
    match i {
        0 => tr("settings_green"),
        1 => tr("settings_teal"),
        2 => tr("settings_blue"),
        3 => tr("settings_purple"),
        4 => tr("settings_raspberry"),
        5 => tr("settings_orange"),
        _ => tr("settings_brown"),
    }
}

fn parse(hex: &str) -> Color32 {
    let n = u32::from_str_radix(hex.trim().trim_start_matches('#'), 16).unwrap_or(0x2E7D32);
    Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8)
}

fn hex(c: Color32) -> String {
    format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b())
}

/// Black or white check on top of a swatch, whichever reads better.
fn on_color(c: Color32) -> Color32 {
    let lum = (0.299 * f32::from(c.r()) + 0.587 * f32::from(c.g()) + 0.114 * f32::from(c.b())) / 255.0;
    if lum > 0.6 {
        Color32::from_rgb(0x1b, 0x1b, 0x1b)
    } else {
        Color32::WHITE
    }
}

impl Settings {
    pub(super) fn look(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, cfg: &mut Config) {
        section(ui, Some(tr("settings_appearance")), None, |ui| {
            let s = Theme::get(ui.ctx()).scheme;
            let seed = cfg.appearance.seed.clone();
            let custom = !SWATCHES.iter().any(|c| c.eq_ignore_ascii_case(&seed));
            let mut pick: Option<String> = None;
            item(ui, false, |ui| {
                ui.label(TypeRole::BodyLarge.style().rich(tr("settings_main_colour"), s.on_surface));
                ui.add_space(12.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(12.0, 12.0);
                    for (i, sw) in SWATCHES.iter().enumerate() {
                        let col = parse(sw);
                        let on = sw.eq_ignore_ascii_case(&seed);
                        let r = dot(ui, ("cm-swatch", i), col, on, false);
                        tip(&r, swatch_name(i));
                        if r.clicked() && !on {
                            pick = Some((*sw).to_owned());
                        }
                    }
                    // Any colour: the picker opens under the swatches.
                    let col = self.picking.unwrap_or_else(|| parse(&seed));
                    let r = dot(ui, "cm-swatch-any", col, custom || self.picking.is_some(), !custom && self.picking.is_none());
                    tip(&r, tr("settings_custom_colour"));
                    if r.clicked() {
                        self.custom_open = !self.custom_open;
                    }
                });
                if self.custom_open {
                    ui.add_space(12.0);
                    let mut col = self.picking.unwrap_or_else(|| parse(&seed));
                    if egui::color_picker::color_picker_color32(ui, &mut col, egui::color_picker::Alpha::Opaque) {
                        self.picking = Some(col);
                    }
                    // Saved once the pointer lets go, not on every step of a drag.
                    if let Some(p) = self.picking.filter(|_| !ui.input(|i| i.pointer.any_down())) {
                        self.picking = None;
                        if !hex(p).eq_ignore_ascii_case(&seed) {
                            pick = Some(hex(p));
                        }
                    }
                }
            });
            if let Some(seed) = pick {
                cfg.appearance.seed = seed;
                self.save(c, cfg, None);
            }

            let mode_tip = if cfg!(target_os = "linux") { tr("settings_like_the_system") } else { tr("settings_like_windows") };
            let mut mode = None;
            row(ui, tr("settings_theme"), None, None, |ui| {
                mode = segmented(
                    ui,
                    "mode",
                    cfg.appearance.mode,
                    &[
                        (ThemeMode::System, tr("settings_system"), Some(mode_tip), true),
                        (ThemeMode::Light, tr("settings_light"), Some(tr("settings_always_light")), true),
                        (ThemeMode::Dark, tr("settings_dark"), Some(tr("settings_always_dark")), true),
                    ],
                );
            });
            if let Some(m) = mode {
                cfg.appearance.mode = m;
                self.save(c, cfg, None);
            }
            let mut variant = None;
            row(ui, tr("settings_colourfulness"), None, None, |ui| {
                variant = segmented(
                    ui,
                    "variant",
                    cfg.appearance.variant,
                    &[
                        (SchemeVariant::Fidelity, tr("settings_exact"), Some(tr("settings_the_colour_exactly_as_picked_the")), true),
                        (SchemeVariant::TonalSpot, tr("settings_calm"), Some(tr("settings_muted_tones_like_androids_default")), true),
                        (SchemeVariant::Vibrant, tr("settings_vibrant"), Some(tr("settings_maximum_colour_everywhere")), true),
                    ],
                );
            });
            if let Some(v) = variant {
                cfg.appearance.variant = v;
                self.save(c, cfg, None);
            }
            let mut contrast = None;
            row(ui, tr("settings_contrast_mini_timer"), None, Some(tr("settings_inverted_colours_visible_on_any_background")), |ui| {
                contrast = switch(ui, "contrast", cfg.appearance.mini_contrast, tr("settings_contrast_mini_timer"), Some(tr("settings_inverted_colours_a_dark_pill_in")), true);
            });
            if let Some(on) = contrast {
                cfg.appearance.mini_contrast = on;
                self.save(c, cfg, None);
            }
        });
    }
}

/// A swatch (the web's `.swatch`): a circle that squares up with a ring when picked;
/// `rainbow` draws the "any colour" one before a colour is picked.
fn dot(ui: &mut Ui, salt: impl egui::AsId, col: Color32, on: bool, rainbow: bool) -> egui::Response {
    let theme = Theme::get(ui.ctx());
    let s = theme.scheme;
    let (rect, r) = ui.allocate_exact_size(vec2(48.0, 48.0), Sense::click());
    let id = egui::Id::new(salt);
    // Picked: the corners go from round (24) to 14 on a spring; hovered, it grows a little.
    let k = anim::fraction(ui.ctx(), id.with("on"), if on { 1.0 } else { 0.0 }, theme.motion.fast_spatial);
    let grow = anim::fraction(ui.ctx(), id.with("hover"), if r.hovered() { 1.0 } else { 0.0 }, theme.motion.fast_spatial);
    let rect = Rect::from_center_size(rect.center(), vec2(48.0, 48.0) * (1.0 + 0.06 * grow));
    let radius = 24.0 + (14.0 - 24.0) * k.clamp(0.0, 1.2);
    let p = ui.painter();
    let c = rect.center();
    if k > 0.01 {
        // The ring: a gap in the page's colour, then the swatch's.
        let ring = |grow: f32| CornerRadius::same((radius + grow).round().clamp(0.0, 255.0) as u8);
        p.rect_stroke(rect.expand(3.0), ring(3.0), Stroke::new(2.0 * k.min(1.0), if rainbow { s.on_surface } else { col }), egui::StrokeKind::Outside);
    }
    if rainbow {
        // A hue wheel in slices.
        let rad = rect.width() / 2.0;
        let n = 36;
        for i in 0..n {
            let a0 = i as f32 / n as f32 * std::f32::consts::TAU;
            let a1 = (i + 1) as f32 / n as f32 * std::f32::consts::TAU;
            let hue = egui::ecolor::Hsva::new(i as f32 / n as f32, 0.85, 0.95, 1.0);
            let pts = vec![c, c + rad * egui::vec2(a0.cos(), a0.sin()), c + rad * egui::vec2(a1.cos(), a1.sin())];
            p.add(egui::Shape::convex_polygon(pts, Color32::from(hue), Stroke::NONE));
        }
    } else {
        p.rect_filled(rect, CornerRadius::same(radius.round().clamp(0.0, 255.0) as u8), col);
    }
    if on {
        let check = Rect::from_center_size(c, vec2(22.0, 22.0));
        Icon::Check.widget(false, on_color(col), 22.0).paint_at(ui, check);
    }
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}
