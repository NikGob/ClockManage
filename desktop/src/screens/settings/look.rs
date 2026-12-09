//! "Оформление": the main colour (a few swatches or any colour), light or dark, how colourful,
//! and the contrast mini timer. Any colour is picked by its hue and how vivid it is, in HCT
//! (the space the theme is made in, so equal steps look equal), with the theme it makes.

use std::time::Duration;

use clockmanage_core::config::{SchemeVariant, ThemeMode};
use clockmanage_core::i18n::tr;
use clockmanage_core::Config;
use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{pos2, vec2, Color32, CornerRadius, Margin, Rect, Sense, Shape, Stroke, Ui};
use nikgob_md3e::components::{anim, TextField};
use nikgob_md3e::{from_hct, max_chroma, to_hct, Icon, Theme, TypeRole};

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
                            self.hct = None;
                            self.picking = None;
                            self.pick_at = None;
                            ui.ctx().data_mut(|d| d.remove::<bool>(egui::Id::new("cm-seed-hex-focus")));
                        }
                    }
                    // Any colour: the picker opens under the swatches.
                    let col = self.picking.unwrap_or_else(|| parse(&seed));
                    let r = dot(ui, "cm-swatch-any", col, custom || self.picking.is_some(), !custom && self.picking.is_none());
                    tip(&r, tr("settings_custom_colour"));
                    if r.clicked() {
                        self.custom_open = !self.custom_open;
                        if !self.custom_open {
                            ui.ctx().data_mut(|d| d.remove::<bool>(egui::Id::new("cm-seed-hex-focus")));
                        }
                    }
                });
                if self.custom_open {
                    ui.add_space(16.0);
                    let active = pick.as_deref().unwrap_or(&seed);
                    if let Some(hex) = self.custom_picker(ui, active, cfg.appearance.variant, pick.is_some())
                        && pick.is_none()
                    {
                        pick = Some(hex);
                    }
                } else if let Some(p) = self.picking.take() {
                    self.pick_at = None;
                    if pick.is_none() && !hex(p).eq_ignore_ascii_case(&seed) {
                        pick = Some(hex(p));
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

/// A colour from the sliders: hue, the share of the most chroma there, tone.
fn of_hct(v: [f32; 3]) -> Color32 {
    let (h, t) = (f64::from(v[0]), f64::from(v[2]));
    from_hct(h, f64::from(v[1]) * max_chroma(h, t), t)
}

impl Settings {
    /// Any colour: the colour and its code, its hue and how vivid it is on two sliders, and the
    /// theme it makes. Returns the colour to save: once the pointer lets go of a slider, after a
    /// short pause when nudged with the arrow keys, or when a code is entered.
    fn custom_picker(&mut self, ui: &mut Ui, seed: &str, variant: SchemeVariant, swatch_picked: bool) -> Option<String> {
        let theme = Theme::get(ui.ctx());
        let s = theme.scheme;
        // The sliders' place: kept while picking and after it was saved (a grey keeps its hue),
        // from the saved colour otherwise. The tone stays in the middle, where every hue can be
        // vivid.
        let mut v = match self.hct {
            Some(v) if self.picking.is_some() || hex(of_hct(v)).eq_ignore_ascii_case(seed) => v,
            _ => {
                let [h, c, t] = to_hct(parse(seed));
                let t = t.clamp(30.0, 75.0);
                [h as f32, (c / max_chroma(h, t).max(1.0)).clamp(0.0, 1.0) as f32, t as f32]
            }
        };
        let col = of_hct(v);
        let mut out = None;
        egui::Frame::new().fill(s.surface_container_high).corner_radius(CornerRadius::same(24)).inner_margin(Margin::same(20)).show(ui, |ui| {
            ui.set_width(ui.available_width().min(440.0));
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            // The colour, big, and its code (typed in, it's taken on Enter).
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                let (r, _) = ui.allocate_exact_size(vec2(56.0, 56.0), Sense::hover());
                ui.painter().rect_filled(r, CornerRadius::same(16), col);
                let focus_key = egui::Id::new("cm-seed-hex-focus");
                let had_focus = !swatch_picked && ui.ctx().data(|d| d.get_temp::<bool>(focus_key)).unwrap_or(false);
                if !had_focus {
                    self.hex = hex(col);
                }
                let typed = parse_hex(&self.hex);
                let bad = had_focus && typed.is_none() && !self.hex.trim().is_empty();
                let field = TextField::new(&mut self.hex, tr("settings_colour_code")).outlined().width(180.0).id_salt("cm-seed-hex");
                let field = if bad { field.error(tr("settings_like_7886ab")) } else { field };
                let f = field.show(ui);
                let focus = !swatch_picked && f.response.has_focus();
                ui.ctx().data_mut(|d| d.insert_temp(focus_key, focus));
                if !swatch_picked && (f.submitted || (had_focus && !focus)) && typed.is_some_and(|c| !hex(c).eq_ignore_ascii_case(seed)) {
                    out = typed.map(hex);
                    self.hct = None;
                    self.picking = None;
                    self.pick_at = None;
                }
            });
            ui.add_space(20.0);
            let tone = f64::from(v[2]);
            let label = |ui: &mut Ui, t: &str| {
                ui.label(TypeRole::LabelLarge.style().rich(t, s.on_surface_variant));
                ui.add_space(8.0);
            };
            let (mut changed, mut by_key) = (false, false);
            label(ui, tr("settings_hue"));
            // The rainbow at its most vivid in this tone.
            let hue_at = |k: f32| {
                let h = f64::from(k) * 360.0;
                from_hct(h, max_chroma(h, tone), tone)
            };
            let (hue_pick, hue_focus) = gradient(ui, "cm-seed-hue", tr("settings_hue"), v[0] / 360.0, col, hue_at);
            if let Some((k, key)) = hue_pick {
                v[0] = k * 360.0;
                changed = true;
                by_key |= key;
            }
            ui.add_space(16.0);
            label(ui, tr("settings_vividness"));
            let hue = v;
            let (chroma_pick, chroma_focus) = gradient(ui, "cm-seed-chroma", tr("settings_vividness"), v[1], col, move |k| of_hct([hue[0], k, hue[2]]));
            if let Some((k, key)) = chroma_pick {
                v[1] = k;
                changed = true;
                by_key |= key;
            }
            let now = ui.input(|i| i.time);
            if changed {
                self.hct = Some(v);
                self.picking = Some(of_hct(v));
                self.pick_at = by_key.then_some(now + 0.4);
            }
            let sliders_focused = hue_focus || chroma_focus;
            let ready = self.pick_at.is_none_or(|t| now >= t || !sliders_focused);
            if let Some(p) = self.picking.filter(|_| !ui.input(|i| i.pointer.any_down()) && ready) {
                self.picking = None;
                self.pick_at = None;
                if !hex(p).eq_ignore_ascii_case(seed) {
                    out = Some(hex(p));
                }
            } else if let Some(t) = self.pick_at {
                ui.ctx().request_repaint_after(Duration::from_secs_f64((t - now).max(0.01)));
            }
            // What the theme comes out as: its main colours, as the app will wear them.
            ui.add_space(20.0);
            label(ui, tr("settings_the_theme_it_makes"));
            let c = of_hct(v);
            let seed_rgb = (u32::from(c.r()) << 16) | (u32::from(c.g()) << 8) | u32::from(c.b());
            let sc = crate::app::scheme_of(seed_rgb, variant, theme.dark);
            let pairs = [
                (sc.primary, sc.on_primary),
                (sc.primary_container, sc.on_primary_container),
                (sc.secondary_container, sc.on_secondary_container),
                (sc.tertiary_container, sc.on_tertiary_container),
                (sc.surface_container_highest, sc.on_surface),
            ];
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                for (bg, fg) in pairs {
                    let (r, _) = ui.allocate_exact_size(vec2(48.0, 36.0), Sense::hover());
                    ui.painter().rect_filled(r, CornerRadius::same(12), bg);
                    let g = ui.painter().layout_job(TypeRole::LabelLarge.style().job("Aa".to_owned(), fg));
                    ui.painter().galley(r.center() - g.size() / 2.0, g, fg);
                }
            });
        });
        out
    }
}

/// `#RRGGBB` (the `#` may be left out, `#RGB` too) as a colour.
fn parse_hex(text: &str) -> Option<Color32> {
    let t = text.trim().trim_start_matches('#');
    let full: String = match t.len() {
        3 => t.chars().flat_map(|c| [c, c]).collect(),
        6 => t.to_owned(),
        _ => return None,
    };
    let n = u32::from_str_radix(&full, 16).ok()?;
    Some(Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8))
}

/// A pill-shaped slider over a gradient (`at(k)` is its colour at 0..1) with a round thumb in
/// `thumb`. Returns `(picked, focus)`: the new place with whether an arrow key moved it, and
/// whether the slider holds the focus.
fn gradient(ui: &mut Ui, salt: &str, label: &str, value: f32, thumb: Color32, at: impl Fn(f32) -> Color32) -> (Option<(f32, bool)>, bool) {
    const H: f32 = 28.0;
    let s = Theme::get(ui.ctx()).scheme;
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, H + 8.0), Sense::hover());
    let id = egui::Id::new(salt);
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    let track = Rect::from_center_size(rect.center(), vec2(w, H));
    let r = H / 2.0;
    let (x0, x1) = (track.left() + r, track.right() - r);
    let mut out = None;
    if resp.is_pointer_button_down_on() || resp.dragged() {
        if let Some(p) = resp.interact_pointer_pos() {
            out = Some((((p.x - x0) / (x1 - x0).max(1.0)).clamp(0.0, 1.0), false));
        }
    }
    if resp.clicked() || resp.drag_started() {
        resp.request_focus();
    }
    if resp.has_focus() {
        let (l, rt, shift) = ui.input(|i| (i.key_pressed(egui::Key::ArrowLeft), i.key_pressed(egui::Key::ArrowRight), i.modifiers.shift));
        let step = if shift { 0.05 } else { 0.01 };
        if l || rt {
            out = Some(((value + if rt { step } else { -step }).clamp(0.0, 1.0), true));
        }
    }
    resp.widget_info(|| egui::WidgetInfo::slider(true, f64::from(value), label));
    if resp.hovered() || resp.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let p = ui.painter();
    // The pill: round ends in the end colours, slices of the gradient between them.
    p.circle_filled(pos2(x0, track.center().y), r, at(0.0));
    p.circle_filled(pos2(x1, track.center().y), r, at(1.0));
    let n = 64;
    let mut mesh = Mesh::default();
    for i in 0..=n {
        let k = i as f32 / n as f32;
        let x = x0 + (x1 - x0) * k;
        let c = at(k);
        mesh.vertices.push(Vertex { pos: pos2(x, track.top()), uv: WHITE_UV, color: c });
        mesh.vertices.push(Vertex { pos: pos2(x, track.bottom()), uv: WHITE_UV, color: c });
        if i > 0 {
            let j = 2 * i as u32;
            mesh.add_triangle(j - 2, j - 1, j);
            mesh.add_triangle(j - 1, j + 1, j);
        }
    }
    p.add(Shape::mesh(mesh));
    // The thumb: the picked colour in a white ring, a thin shadow line around it.
    let v = out.map_or(value, |(v, _)| v);
    let c = pos2(x0 + (x1 - x0) * v, track.center().y);
    let focus = resp.has_focus();
    p.circle_stroke(c, r + 1.0, Stroke::new(1.0, Color32::BLACK.gamma_multiply(0.35)));
    p.circle_filled(c, r, Color32::WHITE);
    p.circle_filled(c, r - 4.0, thumb);
    if focus {
        p.circle_stroke(c, r + 4.0, Stroke::new(2.0, s.secondary));
    }
    (out, focus)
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
