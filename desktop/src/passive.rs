//! Native click-through passive popups ("Nope", break notices) on Windows via a dedicated
//! Direct3D 11 + DirectComposition window (`WS_EX_NOREDIRECTIONBITMAP | WS_EX_TRANSPARENT`).
//!
//! Why: GDI `UpdateLayeredWindow` + per-frame CPU blur/swizzle misses 75/144/240+ Hz VSync,
//! `SetWindowRgn` cuts jagged 1-bit corners without translucency or shadows, and passive notices
//! never need input focus. Pre-baking static card/shadow/text bitmaps into GPU textures once per
//! card and compositing 5 transformed quads via DirectComposition (`Present(1, 0)`) achieves
//! monitor-native VSync FPS while sleeping at 0% CPU when idle.
//!
//! Elsewhere (`not(windows)`) this module is a no-op; `overlay.rs` draws transparent passive
//! viewports directly.

use std::sync::Arc;

use nikgob_md3e::Theme;
use serde_json::Value;

use crate::host::Bridge;

/// Pre-warms the passive popup thread, hidden DirectComposition window, fonts and doodle caches.
pub fn init(bridge: Arc<Bridge>) {
    #[cfg(windows)]
    win::init(bridge);
    #[cfg(not(windows))]
    let _ = bridge;
}

/// Syncs the active UI theme (`ColorScheme` + `reduced_motion`) to the passive renderer.
pub fn sync_theme(theme: Theme) {
    #[cfg(windows)]
    win::sync_theme(theme);
    #[cfg(not(windows))]
    let _ = theme;
}

/// Immediately shows or refreshes a passive popup (`"nope"`, `"break"`, …) on the active monitor.
pub fn show(card: Value, serial: u64, bridge: Arc<Bridge>) {
    #[cfg(windows)]
    win::show(card, serial, bridge);
    #[cfg(not(windows))]
    let _ = (card, serial, bridge);
}

/// Immediately hides any active passive popup (e.g. when a waiting card or user action dismisses it).
pub fn hide() {
    #[cfg(windows)]
    win::hide();
}

#[cfg(any(windows, test))]
mod render {
    use std::sync::Arc;

    use clockmanage_core::i18n::tr;
    use egui::{Align, Color32, Pos2, Rect, Vec2, epaint, pos2, vec2};
    use nikgob_md3e::{ColorScheme, Spring, Theme, TypeRole, TypeStyle};
    use serde_json::Value;
    use tiny_skia::{FillRule, Paint, Path, PathBuilder, Pixmap, Transform};

    pub(super) use crate::overlay::{EXIT_SEC, auto_hide_sec, s_bool, s_str};
    use crate::widgets::doodle::{self, Doodle, Moves};

    pub(super) const MARGIN: f32 = 40.0;
    pub(super) const TOP_ART: f32 = 112.0;
    pub(super) const BUBBLE_ART: f32 = 200.0;
    pub(super) const ENTRANCE_SEC: f64 = 1.2;

    pub(super) fn spring_k(spring: Spring, t: f64) -> f32 {
        if t <= 0.0 {
            return 0.0;
        }
        1.0 - spring.solve(1.0, 0.0, t as f32).0
    }

    pub(super) fn rise(t: f64, i: usize, spring: Spring, reduced: bool) -> (f32, f32) {
        if reduced {
            return (0.0, 1.0);
        }
        let k = spring_k(spring, t - 0.04 - 0.045 * i as f64);
        (14.0 * (1.0 - k), k.clamp(0.0, 1.0))
    }

    pub(super) fn bubble_spring(t: f64) -> f32 {
        const SAMPLE: [f32; 37] = [
            0.0, 0.033, 0.118, 0.235, 0.367, 0.503, 0.631, 0.748, 0.847, 0.929, 0.992, 1.038, 1.069, 1.087, 1.094, 1.094, 1.087, 1.077, 1.065, 1.052, 1.04, 1.028, 1.018, 1.01, 1.003,
            0.998, 0.994, 0.992, 0.991, 0.991, 0.991, 0.992, 0.993, 0.995, 0.996, 0.997, 1.0,
        ];
        let u = (t / 0.620).clamp(0.0, 1.0) as f32;
        let x = u * (SAMPLE.len() - 1) as f32;
        let i = (x.floor() as usize).min(SAMPLE.len() - 2);
        SAMPLE[i] + (SAMPLE[i + 1] - SAMPLE[i]) * (x - i as f32)
    }

    #[derive(Default)]
    pub(super) struct PassiveState {
        pub(super) serial: u64,
        pub(super) card: Option<Value>,
        pub(super) shown_at: Option<f64>,
        pub(super) left_at: Option<f64>,
        pub(super) hide_at: Option<f64>,
        pub(super) doodle: Option<Doodle>,
        pub(super) monitor: Option<([i32; 4], f32)>,
        pub(super) visible_on_screen: bool,
    }

    impl PassiveState {
        pub(super) fn reset(&mut self) {
            self.card = None;
            self.shown_at = None;
            self.left_at = None;
            self.hide_at = None;
            self.doodle = None;
            self.visible_on_screen = false;
        }

        /// Applies `card` at monotonic seconds `now`. Returns `true` when layout/shadow caches must
        /// be rebuilt freshly (or `false` on a live same-kind update where text refreshes without
        /// restarting the entrance animation).
        pub(super) fn apply_card(&mut self, card: Value, serial: u64, now: f64) -> bool {
            let kind = s_str(&card, "kind");
            let preview = s_bool(&card, "preview");
            let same = self.left_at.is_none()
                && self.card.as_ref().is_some_and(|old| s_str(old, "kind") == kind && !preview && !s_bool(old, "preview"));
            if same {
                self.serial = serial;
                self.hide_at = Some(now + auto_hide_sec(&card));
                self.card = Some(card);
                false
            } else {
                self.serial = serial;
                self.card = Some(card);
                self.anchor_fresh_timing(now);
                true
            }
        }

        /// Anchors `shown_at`, `hide_at`, and the `Doodle` start clock to `now` after static
        /// textures and swapchain resize finish so Frame 0 starts cleanly at `t = 0.0`.
        pub(super) fn anchor_fresh_timing(&mut self, now: f64) {
            let Some(card) = self.card.as_ref() else { return };
            let kind = s_str(card, "kind");
            let extra = if kind == "break" { 1800.0 } else { 1200.0 };
            let pick = self.serial.wrapping_mul(2_654_435_761) ^ (now * 1000.0) as u64;
            self.shown_at = Some(now);
            self.left_at = None;
            self.hide_at = Some(now + auto_hide_sec(card));
            self.doodle = Some(Doodle::new(kind, pick, now + 0.04, extra, kind != "nope").moves(Moves::for_card(kind)));
        }
    }

    #[derive(Clone)]
    pub(super) struct RenderedGalley {
        pub(super) pm: Option<Pixmap>,
        pub(super) min_x: i32,
        pub(super) min_y: i32,
        pub(super) logical_size: Vec2,
    }

    pub(super) struct CardLayout {
        pub(super) is_nope: bool,
        pub(super) size: Vec2,
        pub(super) row1: f32,
        pub(super) title: RenderedGalley,
        pub(super) sub: Option<RenderedGalley>,
        pub(super) prev: Option<RenderedGalley>,
        pub(super) ppp: f32,
    }

    pub(super) struct ShadowSpec {
        pub(super) offset_y_dp: f32,
        pub(super) spread_dp: f32,
        pub(super) blur_r_dp: f32,
        pub(super) opacity: f32,
    }

    pub(super) const BUBBLE_SHADOW: ShadowSpec = ShadowSpec { offset_y_dp: 6.0, spread_dp: 1.0, blur_r_dp: 8.0, opacity: 0.30 };
    pub(super) const TOP_CARD_SHADOW: ShadowSpec = ShadowSpec { offset_y_dp: 4.0, spread_dp: 1.0, blur_r_dp: 5.0, opacity: 0.26 };

    pub(super) struct CachedShadow {
        pub(super) pm: Pixmap,
        pub(super) pad_x: f32,
        pub(super) pad_y: f32,
        pub(super) offset_y_px: f32,
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    pub(super) struct BgKey {
        pub(super) card_w_bits: u32,
        pub(super) card_h_bits: u32,
        pub(super) is_nope: bool,
        pub(super) shadow_color: Color32,
        pub(super) fill_color: Color32,
        pub(super) ppp_bits: u32,
    }

    impl BgKey {
        pub(super) fn from_layout(lay: &CardLayout, scheme: &ColorScheme) -> Self {
            Self {
                card_w_bits: lay.size.x.to_bits(),
                card_h_bits: lay.size.y.to_bits(),
                is_nope: lay.is_nope,
                shadow_color: scheme.shadow,
                fill_color: scheme.surface_container_high,
                ppp_bits: lay.ppp.to_bits(),
            }
        }
    }

    pub(super) struct BakedBackground {
        pub(super) pm: Pixmap,
        pub(super) pad_x_dp: f32,
        pub(super) pad_y_dp: f32,
        pub(super) offset_y_dp: f32,
    }

    pub(super) fn new_headless_context() -> egui::Context {
        let ctx = egui::Context::default();
        let mut defs = egui::FontDefinitions::default();
        crate::prepare_fonts(&mut defs);
        ctx.set_fonts(defs);
        ctx.all_styles_mut(|style| crate::text_rendering().apply_to_visuals(&mut style.visuals));
        ctx
    }

    pub(super) fn apply_theme_to_context(ctx: &egui::Context, theme: Theme) {
        theme.install(ctx);
        ctx.all_styles_mut(|style| crate::text_rendering().apply_to_visuals(&mut style.visuals));
    }

    /// Lays out and rasterizes a card's title, subtitle, and optional preview line using `ctx`.
    pub(super) fn build_layout(ctx: &egui::Context, card: &Value, theme: &Theme, ppp: f32) -> CardLayout {
        let kind = s_str(card, "kind");
        let is_nope = kind == "nope";
        let preview = s_bool(card, "preview");
        let title_str = s_str(card, "title");
        let text_str = s_str(card, "text");
        let max_text = if is_nope { 480.0 } else { 640.0 - 16.0 - TOP_ART - 20.0 - 32.0 };
        let s = theme.scheme;

        let make_job = |text: &str, style: TypeStyle, color: Color32| {
            let mut job = egui::text::LayoutJob::simple(text.to_owned(), style.font_id(), color, max_text);
            if is_nope {
                job.halign = Align::Center;
            }
            if let Some(sec) = job.sections.first_mut() {
                sec.format.line_height = Some(style.line_height);
                sec.format.extra_letter_spacing = style.tracking;
            }
            job
        };

        let mut raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(2000.0, 1200.0))),
            ..Default::default()
        };
        raw.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(ppp);

        let mut g_title: Option<Arc<egui::Galley>> = None;
        let mut g_sub: Option<Arc<egui::Galley>> = None;
        let mut g_prev: Option<Arc<egui::Galley>> = None;

        let mut out = ctx.run_ui(raw, |ui| {
            let p = ui.painter();
            if is_nope {
                g_title = Some(p.layout_job(make_job(title_str, TypeRole::DisplayMedium.style(), s.on_surface)));
                if !text_str.is_empty() {
                    g_sub = Some(p.layout_job(make_job(text_str, TypeStyle::new(18.0, 24.0, 400, 0.0), s.on_surface_variant)));
                }
            } else {
                g_title = Some(p.layout_job(make_job(title_str, TypeRole::HeadlineLarge.style(), s.on_surface)));
                if !text_str.is_empty() {
                    g_sub = Some(p.layout_job(make_job(text_str, TypeRole::BodyLarge.style(), s.on_surface_variant)));
                }
            }
            if preview {
                g_prev = Some(p.layout_job(make_job(tr("overlay_preview_this_is_how_the_alert"), TypeRole::LabelMedium.emphasized(), s.on_surface_variant)));
            }
        });
        out.textures_delta.clear();

        let g_title = g_title.expect("title galley");
        let (title, sub, prev) = ctx.fonts(|f| {
            let atlas = f.image();
            (
                rasterize_galley(&atlas, &g_title, s.on_surface, ppp),
                g_sub.as_ref().map(|g| rasterize_galley(&atlas, g, s.on_surface_variant, ppp)),
                g_prev.as_ref().map(|g| rasterize_galley(&atlas, g, s.on_surface_variant, ppp)),
            )
        });

        let widest = [Some(&title), sub.as_ref(), prev.as_ref()]
            .into_iter()
            .flatten()
            .map(|g| g.logical_size.x)
            .fold(0.0, f32::max);

        if is_nope {
            let h = 24.0
                + BUBBLE_ART
                + 4.0
                + title.logical_size.y
                + sub.as_ref().map_or(0.0, |g| 4.0 + g.logical_size.y)
                + prev.as_ref().map_or(0.0, |g| 12.0 + g.logical_size.y)
                + 28.0;
            CardLayout {
                is_nope: true,
                size: vec2(widest.max(BUBBLE_ART) + 80.0, h),
                row1: 0.0,
                title,
                sub,
                prev,
                ppp,
            }
        } else {
            let row1 = title.logical_size.y.max(TOP_ART / 2.0 - 2.0);
            let below = sub.as_ref().map_or(0.0, |g| g.logical_size.y) + prev.as_ref().map_or(0.0, |g| g.logical_size.y + 4.0);
            let row2 = below.max(TOP_ART / 2.0 - 2.0);
            CardLayout {
                is_nope: false,
                size: vec2(16.0 + TOP_ART + 20.0 + widest + 32.0, 32.0 + row1 + 4.0 + row2),
                row1,
                title,
                sub,
                prev,
                ppp,
            }
        }
    }

    pub(super) fn rasterize_galley(atlas: &egui::ColorImage, galley: &egui::Galley, fallback: Color32, ppp: f32) -> RenderedGalley {
        let logical_size = galley.size();
        if galley.is_empty() || !galley.mesh_bounds.is_positive() {
            return RenderedGalley { pm: None, min_x: 0, min_y: 0, logical_size };
        }
        let mb = galley.mesh_bounds;
        let min_x = (mb.min.x * ppp).floor() as i32 - 1;
        let min_y = (mb.min.y * ppp).floor() as i32 - 1;
        let max_x = (mb.max.x * ppp).ceil() as i32 + 1;
        let max_y = (mb.max.y * ppp).ceil() as i32 + 1;
        let w = (max_x - min_x).max(1) as u32;
        let h = (max_y - min_y).max(1) as u32;
        let Some(mut pm) = Pixmap::new(w, h) else {
            return RenderedGalley { pm: None, min_x: 0, min_y: 0, logical_size };
        };

        let [aw, ah] = atlas.size;
        let iw = w as i32;
        let ih = h as i32;
        let dst_pixels = pm.data_mut();

        for placed in &galley.rows {
            let verts = &placed.row.visuals.mesh.vertices[placed.row.visuals.glyph_vertex_range.clone()];
            for q in verts.as_chunks::<4>().0 {
                let u0 = q[0].uv.x.round().max(0.0) as usize;
                let v0 = q[0].uv.y.round().max(0.0) as usize;
                let u1 = (q[3].uv.x.round().max(0.0) as usize).min(aw);
                let v1 = (q[3].uv.y.round().max(0.0) as usize).min(ah);
                if u1 <= u0 || v1 <= v0 {
                    continue;
                }
                let gx0 = ((placed.pos.x + q[2].pos.x.min(q[0].pos.x)) * ppp).round() as i32 - min_x;
                let gy0 = ((placed.pos.y + q[0].pos.y) * ppp).round() as i32 - min_y;
                let vc = if q[0].color == Color32::PLACEHOLDER { fallback } else { q[0].color };
                let [cr, cg, cb, ca] = [u16::from(vc.r()), u16::from(vc.g()), u16::from(vc.b()), u16::from(vc.a())];

                for (dy, ty) in (v0..v1).enumerate() {
                    let py = gy0 + dy as i32;
                    if !(0..ih).contains(&py) {
                        continue;
                    }
                    let atlas_row = &atlas.pixels[ty * aw..ty * aw + aw];
                    let pm_row = &mut dst_pixels[(py as usize) * (w as usize) * 4..];
                    for (dx, tx) in (u0..u1).enumerate() {
                        let px = gx0 + dx as i32;
                        if !(0..iw).contains(&px) {
                            continue;
                        }
                        let t = atlas_row[tx];
                        if t.a() == 0 {
                            continue;
                        }
                        let sr = ((u16::from(t.r()) * cr + 127) / 255) as u8;
                        let sg = ((u16::from(t.g()) * cg + 127) / 255) as u8;
                        let sb = ((u16::from(t.b()) * cb + 127) / 255) as u8;
                        let sa = ((u16::from(t.a()) * ca + 127) / 255) as u8;
                        if sa == 0 {
                            continue;
                        }
                        let off = (px as usize) * 4;
                        if sa == 255 {
                            pm_row[off] = sr;
                            pm_row[off + 1] = sg;
                            pm_row[off + 2] = sb;
                            pm_row[off + 3] = 255;
                        } else {
                            let inv = 255 - u16::from(sa);
                            pm_row[off] = sr.saturating_add(((u16::from(pm_row[off]) * inv + 127) / 255) as u8);
                            pm_row[off + 1] = sg.saturating_add(((u16::from(pm_row[off + 1]) * inv + 127) / 255) as u8);
                            pm_row[off + 2] = sb.saturating_add(((u16::from(pm_row[off + 2]) * inv + 127) / 255) as u8);
                            pm_row[off + 3] = sa.saturating_add(((u16::from(pm_row[off + 3]) * inv + 127) / 255) as u8);
                        }
                    }
                }
            }
        }
        RenderedGalley { pm: Some(pm), min_x, min_y, logical_size }
    }

    pub(super) fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, radius: f32) -> Option<Path> {
        if w <= 0.0 || h <= 0.0 {
            return None;
        }
        let r = radius.clamp(0.0, w.min(h) * 0.5);
        const K: f32 = 0.552_284_8;
        let kr = r * K;
        let mut pb = PathBuilder::new();
        pb.move_to(x + r, y);
        pb.line_to(x + w - r, y);
        pb.cubic_to(x + w - r + kr, y, x + w, y + r - kr, x + w, y + r);
        pb.line_to(x + w, y + h - r);
        pb.cubic_to(x + w, y + h - r + kr, x + w - r + kr, y + h, x + w - r, y + h);
        pb.line_to(x + r, y + h);
        pb.cubic_to(x + r - kr, y + h, x, y + h - r + kr, x, y + h - r);
        pb.line_to(x, y + r);
        pb.cubic_to(x, y + r - kr, x + r - kr, y, x + r, y);
        pb.close();
        pb.finish()
    }

    pub(super) fn box_blur_h(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize) {
        if r == 0 || w == 0 || h == 0 {
            dst.copy_from_slice(src);
            return;
        }
        let win = (2 * r + 1) as u32;
        let half = win / 2;
        for y in 0..h {
            let row_s = &src[y * w..(y + 1) * w];
            let row_d = &mut dst[y * w..(y + 1) * w];
            let mut sum = 0u32;
            for &px in row_s.iter().take((r + 1).min(w)) {
                sum += u32::from(px);
            }
            for x in 0..w {
                row_d[x] = ((sum + half) / win).min(255) as u8;
                let add = x + r + 1;
                if add < w {
                    sum += u32::from(row_s[add]);
                }
                if x >= r {
                    sum -= u32::from(row_s[x - r]);
                }
            }
        }
    }

    pub(super) fn box_blur_v(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize) {
        if r == 0 || w == 0 || h == 0 {
            dst.copy_from_slice(src);
            return;
        }
        let win = (2 * r + 1) as u32;
        let half = win / 2;
        for x in 0..w {
            let mut sum = 0u32;
            for y in 0..=r.min(h - 1) {
                sum += u32::from(src[y * w + x]);
            }
            for y in 0..h {
                dst[y * w + x] = ((sum + half) / win).min(255) as u8;
                let add = y + r + 1;
                if add < h {
                    sum += u32::from(src[add * w + x]);
                }
                if y >= r {
                    sum -= u32::from(src[(y - r) * w + x]);
                }
            }
        }
    }

    /// Generates a Gaussian-approximated (3-pass box blur) drop-shadow pixmap for a rounded card,
    /// cutting out the card's interior so translucent card fills never darken over the shadow.
    pub(super) fn shadow_pixmap(card_w_px: f32, card_h_px: f32, radius_px: f32, spec: &ShadowSpec, shadow_color: Color32, ppp: f32) -> Option<CachedShadow> {
        let r = (spec.blur_r_dp * ppp).round().max(1.0) as usize;
        let spread = (spec.spread_dp * ppp).round().max(0.0);
        let offset_y_px = (spec.offset_y_dp * ppp).round();
        let pad = 3 * r + 2 + offset_y_px.abs().ceil() as usize;
        let sw = (card_w_px + 2.0 * spread).ceil() as usize + 2 * pad;
        let sh = (card_h_px + 2.0 * spread).ceil() as usize + 2 * pad;
        let mut mask_pm = Pixmap::new(sw as u32, sh as u32)?;
        let mut paint = Paint::default();
        paint.set_color_rgba8(255, 255, 255, 255);
        paint.anti_alias = true;

        let path = rounded_rect_path(pad as f32, pad as f32, card_w_px + 2.0 * spread, card_h_px + 2.0 * spread, radius_px + spread)?;
        mask_pm.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);

        let mut buf: Vec<u8> = mask_pm.pixels().iter().map(|p| p.alpha()).collect();
        let mut tmp = vec![0u8; buf.len()];
        for _ in 0..3 {
            box_blur_h(&buf, &mut tmp, sw, sh, r);
            box_blur_v(&tmp, &mut buf, sw, sh, r);
        }

        // Punch out the card interior so translucent bubbles keep their exact surface tint.
        let mut cutout = Pixmap::new(sw as u32, sh as u32)?;
        let card_x = pad as f32 + spread;
        let card_y = pad as f32 + spread - offset_y_px;
        if let Some(card_path) = rounded_rect_path(card_x, card_y, card_w_px, card_h_px, radius_px) {
            cutout.fill_path(&card_path, &paint, FillRule::Winding, Transform::identity(), None);
        }

        let [sr, sg, sb, _] = shadow_color.to_srgba_unmultiplied();
        let mut out = Pixmap::new(sw as u32, sh as u32)?;
        let dst = out.data_mut();
        for ((&blurred_a, cut_px), px_out) in buf.iter().zip(cutout.pixels()).zip(dst.as_chunks_mut::<4>().0) {
            let keep = 255 - u16::from(cut_px.alpha());
            let masked_a = (u16::from(blurred_a) * keep + 127) / 255;
            let a = ((f32::from(masked_a) * spec.opacity).round() as u32).min(255) as u8;
            if a > 0 {
                px_out[0] = ((u16::from(sr) * u16::from(a) + 127) / 255) as u8;
                px_out[1] = ((u16::from(sg) * u16::from(a) + 127) / 255) as u8;
                px_out[2] = ((u16::from(sb) * u16::from(a) + 127) / 255) as u8;
                px_out[3] = a;
            }
        }
        Some(CachedShadow {
            pm: out,
            pad_x: pad as f32 + spread,
            pad_y: pad as f32 + spread,
            offset_y_px,
        })
    }

    /// Pre-bakes the rounded card fill (`94%` for `"nope"`, `96%` for `"break"`) together with its
    /// interior-cutout Gaussian drop shadow into a single premultiplied RGBA pixmap.
    pub(super) fn bake_card_background(card_size_dp: Vec2, is_nope: bool, scheme: &ColorScheme, ppp: f32) -> Option<BakedBackground> {
        let card_w_px = card_size_dp.x * ppp;
        let card_h_px = card_size_dp.y * ppp;
        let (radius_dp, fill_alpha, spec) = if is_nope {
            (48.0, 0.94_f32, &BUBBLE_SHADOW)
        } else {
            (28.0, 0.96_f32, &TOP_CARD_SHADOW)
        };
        let radius_px = radius_dp * ppp;
        let (mut pm, pad_x, pad_y, offset_y_px) = match shadow_pixmap(card_w_px, card_h_px, radius_px, spec, scheme.shadow, ppp) {
            Some(sh) => (sh.pm, sh.pad_x, sh.pad_y, sh.offset_y_px),
            None => {
                let pad = 2.0_f32;
                let w = (card_w_px + 2.0 * pad).ceil().max(4.0) as u32;
                let h = (card_h_px + 2.0 * pad).ceil().max(4.0) as u32;
                (Pixmap::new(w, h)?, pad, pad, 0.0)
            }
        };
        let card_x = pad_x;
        let card_y = pad_y - offset_y_px;
        if let Some(path) = rounded_rect_path(card_x, card_y, card_w_px, card_h_px, radius_px) {
            let [r, g, b, _] = scheme.surface_container_high.to_srgba_unmultiplied();
            let a = (fill_alpha * 255.0).round().clamp(0.0, 255.0) as u8;
            let mut paint = Paint::default();
            paint.set_color_rgba8(r, g, b, a);
            paint.anti_alias = true;
            pm.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
        }
        Some(BakedBackground {
            pm,
            pad_x_dp: pad_x / ppp,
            pad_y_dp: pad_y / ppp,
            offset_y_dp: offset_y_px / ppp,
        })
    }

    /// Computes physical window placement `[x, y, w, h]` on `monitor` (`([mon_x, mon_y, mon_w, mon_h], scale)`).
    pub(super) fn window_rect_px(card_size: Vec2, is_nope: bool, monitor: ([i32; 4], f32)) -> [i32; 4] {
        let ([mon_x, mon_y, mon_w, mon_h], scale) = monitor;
        let ppp = scale.max(1.0);
        if is_nope {
            let (sin_a, cos_a) = 8.0_f32.to_radians().sin_cos();
            let rot_w = card_size.x * cos_a + card_size.y * sin_a;
            let rot_h = card_size.x * sin_a + card_size.y * cos_a;
            let margin_dp = 56.0_f32;
            let mut win_w = ((rot_w * 1.12 + 2.0 * margin_dp) * ppp).ceil().max(16.0) as i32;
            let mut win_h = ((rot_h * 1.12 + 2.0 * margin_dp) * ppp).ceil().max(16.0) as i32;
            if win_w % 2 != 0 {
                win_w += 1;
            }
            if win_h % 2 != 0 {
                win_h += 1;
            }
            [mon_x + (mon_w - win_w) / 2, mon_y + (mon_h - win_h) / 2, win_w, win_h]
        } else {
            let side_pad_dp = 36.0_f32;
            let bottom_pad_dp = 64.0_f32;
            let mut win_w = ((card_size.x + 2.0 * side_pad_dp) * ppp).ceil().max(16.0) as i32;
            let win_h = ((MARGIN + card_size.y + bottom_pad_dp) * ppp).ceil().max(16.0) as i32;
            if win_w % 2 != 0 {
                win_w += 1;
            }
            [mon_x + (mon_w - win_w) / 2, mon_y, win_w, win_h]
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(super) enum QuadSlot {
        Bg,
        Doodle,
        Title,
        Sub,
        Prev,
    }

    #[derive(Clone, Copy, Debug)]
    pub(super) struct CardQuadSpec {
        pub(super) slot: QuadSlot,
        pub(super) verts: [epaint::Vertex; 4],
    }

    #[derive(Clone, Copy, Debug)]
    pub(super) struct CardTexMetrics {
        pub(super) bg_size_dp: Vec2,
        pub(super) bg_pad_dp: Vec2,
        pub(super) bg_offset_y_dp: f32,
        pub(super) doodle_size_dp: Option<f32>,
        pub(super) title_tex_dp: Option<(f32, f32, Vec2)>,
        pub(super) sub_tex_dp: Option<(f32, f32, Vec2)>,
        pub(super) prev_tex_dp: Option<(f32, f32, Vec2)>,
    }

    pub(super) fn galley_metrics_dp(g: &RenderedGalley, tex_px: [u32; 2], ppp: f32) -> (f32, f32, Vec2) {
        (g.min_x as f32 / ppp, g.min_y as f32 / ppp, vec2(tex_px[0] as f32 / ppp, tex_px[1] as f32 / ppp))
    }

    /// Computes up to 5 textured quads (`[tl, tr, br, bl]` in logical dp) for the active card at
    /// `now` with spring scale, `-8°` tilt, vertical slide, per-part `rise`, and premultiplied
    /// white-alpha tinting (`Color32::from_white_alpha`).
    pub(super) fn compute_card_quads(
        st: &PassiveState,
        lay: &CardLayout,
        m: &CardTexMetrics,
        win_px: [u32; 2],
        theme: &Theme,
        now: f64,
    ) -> Vec<CardQuadSpec> {
        let Some(shown_at) = st.shown_at else { return Vec::new() };
        let t = (now - shown_at).max(0.0);
        let out = st.left_at.map(|a| ((now - a) / EXIT_SEC).clamp(0.0, 1.0) as f32);
        let reduced = theme.reduced_motion;
        let fast = theme.motion.fast_spatial;
        let ppp = lay.ppp;
        let win_w_dp = win_px[0] as f32 / ppp;
        let win_h_dp = win_px[1] as f32 / ppp;

        let (card_left_dp, card_top_dp, scale, dy_dp, card_alpha, angle_deg) = if lay.is_nope {
            let (scale, dy, alpha, angle) = if reduced {
                (1.0, 0.0, 1.0, 0.0)
            } else if let Some(q) = out {
                let q = doodle::emph_accel(q);
                (1.0 - 0.3 * q, 20.0 * q, 1.0 - q, 0.0)
            } else {
                let p = bubble_spring(t);
                (0.4 + 0.6 * p, 0.0, p.clamp(0.0, 1.0), -8.0 * (1.0 - p))
            };
            ((win_w_dp - lay.size.x) * 0.5, (win_h_dp - lay.size.y) * 0.5, scale, dy, alpha, angle)
        } else {
            let (dy, alpha) = if reduced {
                (0.0, 1.0)
            } else if let Some(q) = out {
                let q = doodle::emph_accel(q);
                (-0.6 * lay.size.y * q, 1.0 - q)
            } else {
                let k = spring_k(theme.motion.slow_spatial, t);
                (-(1.2 * lay.size.y + MARGIN) * (1.0 - k), k.clamp(0.0, 1.0))
            };
            ((win_w_dp - lay.size.x) * 0.5, MARGIN, 1.0, dy, alpha, 0.0)
        };

        if card_alpha <= 0.002 {
            return Vec::new();
        }

        let cx_dp = card_left_dp + lay.size.x * 0.5;
        let cy_dp = card_top_dp + lay.size.y * 0.5;
        let (sin_a, cos_a) = angle_deg.to_radians().sin_cos();
        let snap_resting = angle_deg.abs() < 1e-4 && (scale - 1.0).abs() < 1e-4 && dy_dp.abs() < 1e-3;

        let transform_pt = |p: Pos2| -> Pos2 {
            let dx = (p.x - cx_dp) * scale;
            let dy = (p.y - cy_dp) * scale;
            pos2(cx_dp + dx * cos_a - dy * sin_a, cy_dp + dy_dp + dx * sin_a + dy * cos_a)
        };

        let make_quad = |slot: QuadSlot, tl_dp: Pos2, size_dp: Vec2, alpha: f32, elem_dy_dp: f32| -> Option<CardQuadSpec> {
            let a_u8 = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
            if a_u8 == 0 || size_dp.x <= 0.0 || size_dp.y <= 0.0 {
                return None;
            }
            let tl = if snap_resting && elem_dy_dp.abs() < 1e-3 {
                pos2((tl_dp.x * ppp).round() / ppp, (tl_dp.y * ppp).round() / ppp)
            } else {
                tl_dp
            };
            let local = [tl, pos2(tl.x + size_dp.x, tl.y), pos2(tl.x + size_dp.x, tl.y + size_dp.y), pos2(tl.x, tl.y + size_dp.y)];
            let uvs = [pos2(0.0, 0.0), pos2(1.0, 0.0), pos2(1.0, 1.0), pos2(0.0, 1.0)];
            let tint = Color32::from_white_alpha(a_u8);
            let mut verts = [epaint::Vertex { pos: Pos2::ZERO, uv: Pos2::ZERO, color: tint }; 4];
            for i in 0..4 {
                verts[i] = epaint::Vertex { pos: transform_pt(local[i]), uv: uvs[i], color: tint };
            }
            Some(CardQuadSpec { slot, verts })
        };

        let mut quads = Vec::with_capacity(5);
        if let Some(bg) = make_quad(
            QuadSlot::Bg,
            pos2(card_left_dp - m.bg_pad_dp.x, card_top_dp - m.bg_pad_dp.y + m.bg_offset_y_dp),
            m.bg_size_dp,
            card_alpha,
            0.0,
        ) {
            quads.push(bg);
        }

        let (dy0, a0) = rise(t, 0, fast, reduced);
        if lay.is_nope {
            if let Some(d_dp) = m.doodle_size_dp
                && let Some(q) = make_quad(
                    QuadSlot::Doodle,
                    pos2(cx_dp - d_dp * 0.5, card_top_dp + 24.0 + dy0),
                    Vec2::splat(d_dp),
                    a0 * card_alpha,
                    dy0,
                )
            {
                quads.push(q);
            }
            let mut y_dp = 24.0 + BUBBLE_ART + 4.0;
            let parts = [
                Some((QuadSlot::Title, &lay.title, m.title_tex_dp, 0.0_f32)),
                lay.sub.as_ref().map(|g| (QuadSlot::Sub, g, m.sub_tex_dp, 4.0)),
                lay.prev.as_ref().map(|g| (QuadSlot::Prev, g, m.prev_tex_dp, 12.0)),
            ];
            for (i, (slot, g, tex_m, gap)) in parts.into_iter().flatten().enumerate() {
                let (dy_i, a_i) = rise(t, i + 1, fast, reduced);
                y_dp += gap;
                if let Some((min_x_dp, min_y_dp, sz_dp)) = tex_m
                    && let Some(q) = make_quad(
                        slot,
                        pos2(cx_dp + min_x_dp, card_top_dp + y_dp + dy_i + min_y_dp),
                        sz_dp,
                        a_i * card_alpha,
                        dy_i,
                    )
                {
                    quads.push(q);
                }
                y_dp += g.logical_size.y;
            }
        } else {
            if let Some(d_dp) = m.doodle_size_dp
                && let Some(q) = make_quad(
                    QuadSlot::Doodle,
                    pos2(card_left_dp + 16.0, card_top_dp + lay.size.y * 0.5 - d_dp * 0.5 + dy0),
                    Vec2::splat(d_dp),
                    a0 * card_alpha,
                    dy0,
                )
            {
                quads.push(q);
            }
            let mid_dp = 16.0 + lay.row1 + 2.0;
            let text_x_dp = card_left_dp + 16.0 + TOP_ART + 20.0;
            let (dy1, a1) = rise(t, 1, fast, reduced);
            if let Some((min_x_dp, min_y_dp, sz_dp)) = m.title_tex_dp
                && let Some(q) = make_quad(
                    QuadSlot::Title,
                    pos2(text_x_dp + min_x_dp, card_top_dp + mid_dp - 2.0 - lay.title.logical_size.y + dy1 + min_y_dp),
                    sz_dp,
                    a1 * card_alpha,
                    dy1,
                )
            {
                quads.push(q);
            }
            let mut y_dp = card_top_dp + mid_dp + 2.0;
            if let Some(g) = &lay.sub {
                let (dy2, a2) = rise(t, 2, fast, reduced);
                if let Some((min_x_dp, min_y_dp, sz_dp)) = m.sub_tex_dp
                    && let Some(q) = make_quad(QuadSlot::Sub, pos2(text_x_dp + min_x_dp, y_dp + dy2 + min_y_dp), sz_dp, a2 * card_alpha, dy2)
                {
                    quads.push(q);
                }
                y_dp += g.logical_size.y + 4.0;
            }
            if let Some(_g) = &lay.prev {
                let (dy3, a3) = rise(t, 3, fast, reduced);
                if let Some((min_x_dp, min_y_dp, sz_dp)) = m.prev_tex_dp
                    && let Some(q) = make_quad(QuadSlot::Prev, pos2(text_x_dp + min_x_dp, y_dp + dy3 + min_y_dp), sz_dp, a3 * card_alpha, dy3)
                {
                    quads.push(q);
                }
            }
        }
        quads
    }
}

#[cfg(windows)]
mod win {
    #![allow(unsafe_code)]

    use std::collections::VecDeque;
    use std::sync::atomic::Ordering;
    use std::sync::{Arc, Mutex, Once, OnceLock};
    use std::time::{Duration, Instant};

    use egui::{Vec2, vec2};
    use nikgob_md3e::{ColorScheme, Theme};
    use serde_json::Value;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, LRESULT, WAIT_FAILED, WAIT_OBJECT_0, WPARAM};
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    use windows_sys::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForSingleObject};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, HTTRANSPARENT, HWND_TOPMOST, MA_NOACTIVATE, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE,
        PeekMessageW, QS_ALLINPUT, RegisterClassExW, SW_HIDE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SetWindowPos, ShowWindow, TranslateMessage, WM_ERASEBKGND,
        WM_MOUSEACTIVATE, WM_NCCALCSIZE, WM_NCHITTEST, WNDCLASSEXW, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    };

    use super::render::*;
    use crate::dcomp::{DCompDevice, DCompTarget, GpuTexture};
    use crate::host::Bridge;

    enum Cmd {
        Show { card: Value, serial: u64, received_at: Instant },
        Hide,
    }

    struct SharedInput {
        cmds: VecDeque<Cmd>,
        theme: Option<Theme>,
        bridge: Option<Arc<Bridge>>,
    }

    struct Mailbox {
        input: Mutex<SharedInput>,
        /// Auto-reset Win32 event HANDLE stored as `isize` so `Mailbox` stays `Send + Sync`.
        wake_event: isize,
    }

    impl Drop for Mailbox {
        fn drop(&mut self) {
            if self.wake_event != 0 {
                unsafe { CloseHandle(self.wake_event as HANDLE) };
            }
        }
    }

    impl Mailbox {
        fn wake(&self) {
            if self.wake_event != 0 {
                unsafe { SetEvent(self.wake_event as HANDLE) };
            }
        }
    }

    static MAILBOX: OnceLock<Arc<Mailbox>> = OnceLock::new();

    fn ensure_started(bridge: Option<Arc<Bridge>>) -> Arc<Mailbox> {
        let mb = MAILBOX.get_or_init(|| {
            let evt = unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) };
            let mb = Arc::new(Mailbox {
                input: Mutex::new(SharedInput { cmds: VecDeque::new(), theme: None, bridge: bridge.clone() }),
                wake_event: evt as isize,
            });
            let thread_mb = mb.clone();
            std::thread::Builder::new()
                .name("cm-passive".into())
                .spawn(move || run_thread(thread_mb))
                .expect("spawn passive popup thread");
            mb
        });
        if let Some(b) = bridge {
            let mut g = mb.input.lock().unwrap_or_else(|e| e.into_inner());
            if g.bridge.is_none() {
                g.bridge = Some(b);
            }
        }
        mb.clone()
    }

    pub fn init(bridge: Arc<Bridge>) {
        let _ = ensure_started(Some(bridge));
    }

    pub fn sync_theme(theme: Theme) {
        let Some(mb) = MAILBOX.get() else { return };
        let changed = {
            let mut g = mb.input.lock().unwrap_or_else(|e| e.into_inner());
            if g.theme == Some(theme) {
                false
            } else {
                g.theme = Some(theme);
                true
            }
        };
        if changed {
            mb.wake();
        }
    }

    pub fn show(card: Value, serial: u64, bridge: Arc<Bridge>) {
        let mb = ensure_started(Some(bridge.clone()));
        {
            let mut g = mb.input.lock().unwrap_or_else(|e| e.into_inner());
            bridge.passive_visible.store(true, Ordering::Relaxed);
            g.cmds.push_back(Cmd::Show { card, serial, received_at: Instant::now() });
        }
        mb.wake();
    }

    pub fn hide() {
        let Some(mb) = MAILBOX.get() else { return };
        {
            let mut g = mb.input.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(b) = &g.bridge {
                b.passive_visible.store(false, Ordering::Relaxed);
            }
            g.cmds.push_back(Cmd::Hide);
        }
        mb.wake();
    }

    unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        match msg {
            WM_NCHITTEST => HTTRANSPARENT as LRESULT,
            WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
            WM_NCCALCSIZE if wparam != 0 => 0,
            WM_ERASEBKGND => 1,
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    pub(super) fn create_popup_window() -> HWND {
        static REGISTER: Once = Once::new();
        let cls_name: Vec<u16> = "cm-passive-popup\0".encode_utf16().collect();
        REGISTER.call_once(|| {
            let wc = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: 0,
                lpfnWndProc: Some(wndproc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: std::ptr::null_mut(),
                hIcon: std::ptr::null_mut(),
                hCursor: std::ptr::null_mut(),
                hbrBackground: std::ptr::null_mut(),
                lpszMenuName: std::ptr::null(),
                lpszClassName: cls_name.as_ptr(),
                hIconSm: std::ptr::null_mut(),
            };
            unsafe { RegisterClassExW(&wc) };
        });
        let title: Vec<u16> = "ClockManage Passive Notice\0".encode_utf16().collect();
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_NOREDIRECTIONBITMAP | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                cls_name.as_ptr(),
                title.as_ptr(),
                WS_POPUP,
                0,
                0,
                64,
                64,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        if !hwnd.is_null() {
            const DWMWA_NCRENDERING_POLICY: u32 = 2;
            const DWMWA_TRANSITIONS_FORCEDISABLED: u32 = 3;
            const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
            const DWMWA_BORDER_COLOR: u32 = 34;
            let yes: u32 = 1;
            let no_frame: u32 = 1;
            let no_round: u32 = 1;
            let no_color: u32 = 0xFFFF_FFFE;
            unsafe {
                DwmSetWindowAttribute(hwnd, DWMWA_NCRENDERING_POLICY, (&raw const no_frame).cast(), 4);
                DwmSetWindowAttribute(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, (&raw const yes).cast(), 4);
                DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, (&raw const no_round).cast(), 4);
                DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, (&raw const no_color).cast(), 4);
            }
        }
        hwnd
    }

    fn drain_messages() {
        let mut msg: MSG = unsafe { std::mem::zeroed() };
        while unsafe { PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) } != 0 {
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }

    struct BgTex {
        key: BgKey,
        tex: GpuTexture,
        pad_dp: Vec2,
        offset_y_dp: f32,
    }

    struct GalleyTex {
        tex: GpuTexture,
        min_x_dp: f32,
        min_y_dp: f32,
        size_dp: Vec2,
    }

    struct DCompRenderer {
        dev: DCompDevice,
        target: DCompTarget,
        bg: Option<BgTex>,
        title_tex: Option<GalleyTex>,
        sub_tex: Option<GalleyTex>,
        prev_tex: Option<GalleyTex>,
        doodle_tex: Option<GpuTexture>,
        doodle_next_at: Option<f64>,
        doodle_dirty: bool,
        text_dirty: bool,
    }

    impl DCompRenderer {
        fn new(hwnd: HWND, w: u32, h: u32) -> windows::core::Result<Self> {
            let dev = DCompDevice::new()?;
            let target = DCompTarget::new(&dev, hwnd, w, h)?;
            Ok(Self {
                dev,
                target,
                bg: None,
                title_tex: None,
                sub_tex: None,
                prev_tex: None,
                doodle_tex: None,
                doodle_next_at: None,
                doodle_dirty: true,
                text_dirty: true,
            })
        }

        fn recreate(&mut self, hwnd: HWND, w: u32, h: u32) -> bool {
            match Self::new(hwnd, w, h) {
                Ok(next) => {
                    *self = next;
                    true
                }
                Err(err) => {
                    log::warn!("DComp passive device recreate failed: {err:?}");
                    false
                }
            }
        }

        fn clear_card_textures(&mut self) {
            self.bg = None;
            self.title_tex = None;
            self.sub_tex = None;
            self.prev_tex = None;
            self.doodle_tex = None;
            self.doodle_next_at = None;
            self.doodle_dirty = true;
            self.text_dirty = true;
        }

        fn invalidate_theme(&mut self) {
            self.bg = None;
            self.title_tex = None;
            self.sub_tex = None;
            self.prev_tex = None;
            self.doodle_next_at = None;
            self.doodle_dirty = true;
            self.text_dirty = true;
        }

        fn upload_text_textures(&mut self, lay: &CardLayout) -> windows::core::Result<()> {
            if !self.text_dirty {
                return Ok(());
            }
            let upload = |g: &RenderedGalley| -> windows::core::Result<Option<GalleyTex>> {
                let Some(pm) = g.pm.as_ref() else { return Ok(None) };
                let tex = self.dev.upload_premul_rgba(pm.width(), pm.height(), pm.data())?;
                let (min_x_dp, min_y_dp, size_dp) = galley_metrics_dp(g, tex.size, lay.ppp);
                Ok(Some(GalleyTex { tex, min_x_dp, min_y_dp, size_dp }))
            };
            self.title_tex = upload(&lay.title)?;
            self.sub_tex = lay.sub.as_ref().map(upload).transpose()?.flatten();
            self.prev_tex = lay.prev.as_ref().map(upload).transpose()?.flatten();
            self.text_dirty = false;
            Ok(())
        }

        fn ensure_bg(&mut self, lay: &CardLayout, scheme: &ColorScheme) -> windows::core::Result<()> {
            let key = BgKey::from_layout(lay, scheme);
            if self.bg.as_ref().is_some_and(|b| b.key == key) {
                return Ok(());
            }
            if let Some(baked) = bake_card_background(lay.size, lay.is_nope, scheme, lay.ppp) {
                let tex = self.dev.upload_premul_rgba(baked.pm.width(), baked.pm.height(), baked.pm.data())?;
                self.bg = Some(BgTex {
                    key,
                    tex,
                    pad_dp: vec2(baked.pad_x_dp, baked.pad_y_dp),
                    offset_y_dp: baked.offset_y_dp,
                });
            } else {
                self.bg = None;
            }
            Ok(())
        }

        fn ensure_doodle(&mut self, st: &mut PassiveState, art_px: u32, scheme: &ColorScheme, reduced: bool, now: f64) -> bool {
            let Some(d) = st.doodle.as_mut() else {
                self.doodle_tex = None;
                self.doodle_next_at = None;
                self.doodle_dirty = false;
                return true;
            };
            let size_mismatch = self.doodle_tex.as_ref().is_none_or(|t| t.size != [art_px, art_px]);
            let next_due = match d.next_frame_secs(now, reduced) {
                Some(secs) if secs <= 0.0 => true,
                Some(_) => self.doodle_next_at.is_none_or(|at| now + 1e-4 >= at),
                None => false,
            };
            if !self.doodle_dirty && !size_mismatch && !next_due {
                return true;
            }
            let Some(pm) = d.pixmap_at(art_px, now, scheme, reduced) else {
                self.doodle_dirty = false;
                return true;
            };
            let res = if let Some(tex) = self.doodle_tex.as_mut().filter(|t| t.size == [art_px, art_px]) {
                tex.update_premul_rgba(&self.dev, None, art_px, art_px, pm.data())
            } else {
                match self.dev.upload_premul_rgba(art_px, art_px, pm.data()) {
                    Ok(tex) => {
                        self.doodle_tex = Some(tex);
                        Ok(())
                    }
                    Err(e) => Err(e),
                }
            };
            if let Err(err) = res {
                log::warn!("DComp passive doodle upload failed: {err:?}");
                return false;
            }
            self.doodle_dirty = false;
            self.doodle_next_at = d.next_frame_secs(now, reduced).map(|s| if s <= 0.0 { now } else { now + s });
            true
        }

        fn render_frame(&mut self, st: &mut PassiveState, lay: &CardLayout, rect_px: [i32; 4], theme: &Theme, now: f64, sync: bool) -> bool {
            let ppp = lay.ppp;
            let metrics = CardTexMetrics {
                bg_size_dp: self.bg.as_ref().map_or(Vec2::ZERO, |b| vec2(b.tex.size[0] as f32 / ppp, b.tex.size[1] as f32 / ppp)),
                bg_pad_dp: self.bg.as_ref().map_or(Vec2::ZERO, |b| b.pad_dp),
                bg_offset_y_dp: self.bg.as_ref().map_or(0.0, |b| b.offset_y_dp),
                doodle_size_dp: self.doodle_tex.as_ref().map(|t| t.size[0] as f32 / ppp),
                title_tex_dp: self.title_tex.as_ref().map(|t| (t.min_x_dp, t.min_y_dp, t.size_dp)),
                sub_tex_dp: self.sub_tex.as_ref().map(|t| (t.min_x_dp, t.min_y_dp, t.size_dp)),
                prev_tex_dp: self.prev_tex.as_ref().map(|t| (t.min_x_dp, t.min_y_dp, t.size_dp)),
            };
            let specs = compute_card_quads(st, lay, &metrics, self.target.size_px(), theme, now);
            let mut quads: Vec<(&GpuTexture, [egui::epaint::Vertex; 4])> = Vec::with_capacity(specs.len());
            for spec in specs {
                let tex = match spec.slot {
                    QuadSlot::Bg => self.bg.as_ref().map(|b| &b.tex),
                    QuadSlot::Doodle => self.doodle_tex.as_ref(),
                    QuadSlot::Title => self.title_tex.as_ref().map(|t| &t.tex),
                    QuadSlot::Sub => self.sub_tex.as_ref().map(|t| &t.tex),
                    QuadSlot::Prev => self.prev_tex.as_ref().map(|t| &t.tex),
                };
                if let Some(tex) = tex {
                    quads.push((tex, spec.verts));
                }
            }

            self.target.begin_frame(&self.dev, [0.0; 4]);
            if !quads.is_empty() {
                self.dev.draw_quads(&self.target, ppp, &quads);
            }
            let ok = self.target.present(&self.dev, sync);
            let hwnd = self.target.hwnd();
            if !st.visible_on_screen && !hwnd.is_null() {
                let [x, y, w, h] = rect_px;
                unsafe {
                    SetWindowPos(hwnd, HWND_TOPMOST, x, y, w, h, SWP_SHOWWINDOW | SWP_NOACTIVATE);
                }
                st.visible_on_screen = true;
            }
            ok
        }

        fn clear_blank(&mut self) {
            self.target.begin_frame(&self.dev, [0.0; 4]);
            let _ = self.target.present(&self.dev, false);
        }
    }

    fn hide_and_clear(hwnd: HWND, renderer: &mut Option<DCompRenderer>, st: &mut PassiveState, layout: &mut Option<CardLayout>, last_rect_px: &mut Option<[i32; 4]>) {
        if st.visible_on_screen {
            if let Some(r) = renderer.as_mut() {
                r.clear_blank();
            }
            if !hwnd.is_null() {
                unsafe { ShowWindow(hwnd, SW_HIDE) };
            }
        }
        st.reset();
        *layout = None;
        *last_rect_px = None;
        if let Some(r) = renderer.as_mut() {
            r.clear_card_textures();
        }
    }

    enum NextWait {
        Vsync,
        SleepUntil(f64),
    }

    fn next_wait(st: &PassiveState, now: f64, reduced: bool) -> NextWait {
        let Some(shown_at) = st.shown_at else { return NextWait::SleepUntil(now + 1.0) };
        if st.left_at.is_some() {
            return if reduced { NextWait::SleepUntil(now) } else { NextWait::Vsync };
        }
        if !reduced && (now - shown_at) < ENTRANCE_SEC {
            return NextWait::Vsync;
        }
        let mut target = st.hide_at;
        if let Some(d_secs) = st.doodle.as_ref().and_then(|d| d.next_frame_secs(now, reduced)) {
            if d_secs <= 0.0 {
                return NextWait::Vsync;
            }
            let d_at = now + d_secs;
            target = Some(target.map_or(d_at, |h| h.min(d_at)));
        }
        NextWait::SleepUntil(target.unwrap_or(now + 1.0))
    }

    fn wait_for_wake(mb: &Mailbox, deadline: Option<Instant>) {
        loop {
            drain_messages();
            {
                let g = mb.input.lock().unwrap_or_else(|e| e.into_inner());
                if !g.cmds.is_empty() {
                    return;
                }
            }
            let timeout_ms = match deadline {
                None => INFINITE,
                Some(dl) => {
                    let now = Instant::now();
                    if now >= dl {
                        return;
                    }
                    let ms = dl.saturating_duration_since(now).as_millis().min(u128::from(u32::MAX - 1));
                    (ms as u32).max(1)
                }
            };
            let evt = mb.wake_event as HANDLE;
            let res = unsafe { MsgWaitForMultipleObjectsEx(1, &evt, timeout_ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
            if res == WAIT_OBJECT_0 {
                return;
            }
            if res == WAIT_FAILED {
                std::thread::sleep(Duration::from_millis(16));
                return;
            }
        }
    }

    fn has_pending_cmd(mb: &Mailbox) -> bool {
        let g = mb.input.lock().unwrap_or_else(|e| e.into_inner());
        if !g.cmds.is_empty() {
            return true;
        }
        drop(g);
        let evt = mb.wake_event as HANDLE;
        !evt.is_null() && unsafe { WaitForSingleObject(evt, 0) } == WAIT_OBJECT_0
    }

    fn clear_bridge_visible_if_idle(mb: &Mailbox, bridge: &Option<Arc<Bridge>>) {
        if let Some(b) = bridge {
            let g = mb.input.lock().unwrap_or_else(|e| e.into_inner());
            if g.cmds.is_empty() {
                b.passive_visible.store(false, Ordering::Relaxed);
            }
        }
    }

    fn run_thread(mb: Arc<Mailbox>) {
        let epoch = Instant::now();
        let hwnd = create_popup_window();
        let mut renderer = if hwnd.is_null() {
            log::warn!("passive popup window creation failed");
            None
        } else {
            match DCompRenderer::new(hwnd, 64, 64) {
                Ok(r) => Some(r),
                Err(err) => {
                    log::warn!("DComp passive renderer init failed: {err:?}");
                    None
                }
            }
        };

        let ctx = new_headless_context();
        let mut theme = Theme::new(ColorScheme::baseline(true), true).with_reduced_motion(nikgob_md3e::system::reduced_motion());
        {
            let g = mb.input.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(t) = g.theme {
                theme = t;
            }
        }
        apply_theme_to_context(&ctx, theme);
        // Pre-warm parsed SVG arts, noise fields, and egui font atlas before the first popup.
        crate::widgets::doodle::prewarm();
        let mut warm_out = ctx.run_ui(egui::RawInput::default(), |_| {});
        warm_out.textures_delta.clear();

        let mut st = PassiveState::default();
        let mut layout: Option<CardLayout> = None;
        let mut last_rect_px: Option<[i32; 4]> = None;
        let mut last_raised_serial = 0u64;
        let mut pending_fresh = false;

        loop {
            drain_messages();
            let mut theme_changed = false;
            let mut cmds = VecDeque::new();
            let bridge = {
                let mut g = mb.input.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(t) = g.theme
                    && t != theme
                {
                    theme = t;
                    theme_changed = true;
                }
                std::mem::swap(&mut cmds, &mut g.cmds);
                g.bridge.clone()
            };
            if theme_changed {
                apply_theme_to_context(&ctx, theme);
                layout = None;
                if let Some(r) = renderer.as_mut() {
                    r.invalidate_theme();
                }
            }
            for cmd in cmds {
                match cmd {
                    Cmd::Hide => {
                        hide_and_clear(hwnd, &mut renderer, &mut st, &mut layout, &mut last_rect_px);
                        pending_fresh = false;
                    }
                    Cmd::Show { card, serial, received_at } => {
                        let now_cmd = received_at.saturating_duration_since(epoch).as_secs_f64();
                        let mon = crate::winshape::target_monitor_px().unwrap_or(([0, 0, 1920, 1080], 1.0));
                        st.monitor = Some(mon);
                        let fresh = st.apply_card(card, serial, now_cmd);
                        if fresh {
                            pending_fresh = true;
                        }
                        layout = None;
                        if let Some(r) = renderer.as_mut() {
                            r.text_dirty = true;
                        }
                    }
                }
            }

            if st.card.is_none() {
                hide_and_clear(hwnd, &mut renderer, &mut st, &mut layout, &mut last_rect_px);
                clear_bridge_visible_if_idle(&mb, &bridge);
                wait_for_wake(&mb, None);
                continue;
            }

            let mut now = epoch.elapsed().as_secs_f64();
            if !pending_fresh {
                if st.left_at.is_none()
                    && let Some(at) = st.hide_at
                    && now >= at
                {
                    st.left_at = Some(now);
                }
                if let Some(left_at) = st.left_at
                    && (theme.reduced_motion || (now - left_at) >= EXIT_SEC)
                {
                    hide_and_clear(hwnd, &mut renderer, &mut st, &mut layout, &mut last_rect_px);
                    clear_bridge_visible_if_idle(&mb, &bridge);
                    wait_for_wake(&mb, None);
                    continue;
                }
            }

            let monitor = st.monitor.unwrap_or(([0, 0, 1920, 1080], 1.0));
            let ppp = monitor.1.max(1.0);
            if layout.as_ref().is_none_or(|l| (l.ppp - ppp).abs() > 1e-4)
                && let Some(card) = st.card.as_ref()
            {
                layout = Some(build_layout(&ctx, card, &theme, ppp));
                if let Some(r) = renderer.as_mut() {
                    r.text_dirty = true;
                }
            }

            if renderer.is_none() && !hwnd.is_null() {
                renderer = DCompRenderer::new(hwnd, 64, 64).ok();
            }

            let mut presented = false;
            if let (Some(lay), Some(r)) = (layout.as_ref(), renderer.as_mut()) {
                let rect_px = window_rect_px(lay.size, lay.is_nope, monitor);
                let (w, h) = (rect_px[2].max(1) as u32, rect_px[3].max(1) as u32);

                if r.dev.is_device_lost() {
                    r.recreate(hwnd, w, h);
                    last_rect_px = None;
                }

                if last_rect_px != Some(rect_px) {
                    if !hwnd.is_null() {
                        unsafe {
                            SetWindowPos(hwnd, HWND_TOPMOST, rect_px[0], rect_px[1], rect_px[2], rect_px[3], SWP_NOACTIVATE);
                        }
                    }
                    if let Err(err) = r.target.resize(&r.dev, w, h) {
                        log::warn!("DComp passive resize failed: {err:?}");
                        if r.dev.is_device_lost() && r.recreate(hwnd, w, h) {
                            let _ = r.target.resize(&r.dev, w, h);
                        }
                    }
                    last_rect_px = Some(rect_px);
                    if st.visible_on_screen {
                        last_raised_serial = st.serial;
                    }
                } else if st.visible_on_screen && st.serial != last_raised_serial && !hwnd.is_null() {
                    unsafe {
                        SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                    }
                    last_raised_serial = st.serial;
                }

                if (r.upload_text_textures(lay).is_err() || r.ensure_bg(lay, &theme.scheme).is_err())
                    && r.dev.is_device_lost()
                    && r.recreate(hwnd, w, h)
                {
                    let _ = r.upload_text_textures(lay);
                    let _ = r.ensure_bg(lay, &theme.scheme);
                }

                if pending_fresh {
                    let ready_now = epoch.elapsed().as_secs_f64();
                    st.anchor_fresh_timing(ready_now);
                    r.doodle_dirty = true;
                    r.doodle_next_at = None;
                    pending_fresh = false;
                    now = ready_now;
                } else {
                    now = epoch.elapsed().as_secs_f64();
                }

                let art_dp = if lay.is_nope { BUBBLE_ART } else { TOP_ART };
                let art_px = (art_dp * ppp).round().max(4.0) as u32;
                if !r.ensure_doodle(&mut st, art_px, &theme.scheme, theme.reduced_motion, now) && r.dev.is_device_lost() && r.recreate(hwnd, w, h) {
                    let _ = r.upload_text_textures(lay);
                    let _ = r.ensure_bg(lay, &theme.scheme);
                    let _ = r.ensure_doodle(&mut st, art_px, &theme.scheme, theme.reduced_motion, now);
                }

                let was_visible = st.visible_on_screen;
                presented = r.render_frame(&mut st, lay, rect_px, &theme, now, was_visible);
                if !was_visible && st.visible_on_screen {
                    last_raised_serial = st.serial;
                }
                if !presented && r.dev.is_device_lost() && r.recreate(hwnd, w, h) {
                    let _ = r.upload_text_textures(lay);
                    let _ = r.ensure_bg(lay, &theme.scheme);
                    let _ = r.ensure_doodle(&mut st, art_px, &theme.scheme, theme.reduced_motion, now);
                    presented = r.render_frame(&mut st, lay, rect_px, &theme, now, false);
                }
            }

            match next_wait(&st, now, theme.reduced_motion) {
                NextWait::Vsync => {
                    drain_messages();
                    if !presented && !has_pending_cmd(&mb) {
                        wait_for_wake(&mb, Some(Instant::now() + Duration::from_millis(8)));
                    }
                }
                NextWait::SleepUntil(until_sec) => {
                    let dl = epoch + Duration::from_secs_f64(until_sec.max(0.0));
                    wait_for_wake(&mb, Some(dl));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::render::*;
    use egui::{Color32, vec2};
    use nikgob_md3e::{ColorScheme, Theme};

    fn nope_card(title: &str, text: &str, auto_hide_ms: u64) -> serde_json::Value {
        json!({
            "kind": "nope",
            "passive": true,
            "title": title,
            "text": text,
            "auto_hide_ms": auto_hide_ms,
        })
    }

    fn break_card(title: &str, text: &str, auto_hide_ms: u64) -> serde_json::Value {
        json!({
            "kind": "break",
            "passive": true,
            "title": title,
            "text": text,
            "auto_hide_ms": auto_hide_ms,
        })
    }

    #[test]
    fn live_same_passive_card_refreshes_words_and_auto_hide_deadline() {
        let mut st = PassiveState::default();
        assert!(st.apply_card(nope_card("Не-а", "Telegram — после учёбы", 3000), 1, 10.0));
        assert_eq!(st.shown_at, Some(10.0));
        assert_eq!(st.hide_at, Some(13.0));

        assert!(!st.apply_card(nope_card("Не-а", "Discord — после учёбы", 4000), 2, 12.5));
        assert_eq!(st.serial, 2);
        assert_eq!(st.shown_at, Some(10.0));
        assert!(st.left_at.is_none());
        assert_eq!(st.hide_at, Some(16.5));
        assert_eq!(s_str(st.card.as_ref().unwrap(), "text"), "Discord — после учёбы");
    }

    #[test]
    fn passive_card_arriving_mid_exit_clears_left_at_and_restarts_fresh() {
        let mut st = PassiveState::default();
        st.apply_card(nope_card("Не-а", "Telegram", 3000), 1, 10.0);
        st.left_at = Some(13.0);

        assert!(st.apply_card(nope_card("Не-а", "Discord", 3000), 2, 13.1));
        assert_eq!(st.serial, 2);
        assert!(st.left_at.is_none());
        assert_eq!(st.shown_at, Some(13.1));
        assert_eq!(st.hide_at, Some(16.1));
    }

    #[test]
    fn window_rect_gives_generous_room_for_tilt_overshoot_and_shadow() {
        let mon = ([100, 50, 1920, 1080], 1.5);
        let bubble = window_rect_px(egui::vec2(360.0, 340.0), true, mon);
        assert!(bubble[2] > (360.0 * 1.5 * 1.12) as i32);
        assert!(bubble[3] > (340.0 * 1.5 * 1.12) as i32);
        let cx = bubble[0] + bubble[2] / 2;
        let cy = bubble[1] + bubble[3] / 2;
        assert!((cx - (100 + 1920 / 2)).abs() <= 1);
        assert!((cy - (50 + 1080 / 2)).abs() <= 1);

        let top = window_rect_px(egui::vec2(480.0, 144.0), false, mon);
        assert_eq!(top[1], 50);
        assert!(top[2] > (480.0 * 1.5) as i32);
        assert!(top[3] > ((MARGIN + 144.0) * 1.5) as i32);
    }

    #[test]
    fn gaussian_shadow_is_symmetric_soft_and_cut_out_inside() {
        let s = ColorScheme::baseline(true);
        let sh = shadow_pixmap(200.0, 120.0, 28.0, &BUBBLE_SHADOW, s.shadow, 1.0).expect("shadow");
        let w = sh.pm.width() as usize;
        let h = sh.pm.height() as usize;
        let center_px = sh.pm.pixel(w as u32 / 2, h as u32 / 2).expect("center");
        assert_eq!(center_px.alpha(), 0);
        let below_card = sh.pm.pixel(w as u32 / 2, (sh.pad_y + 120.0 + 4.0) as u32).expect("below");
        assert!(below_card.alpha() > 5);
        for x in 0..w / 2 {
            let a = sh.pm.pixel(x as u32, h as u32 / 2).unwrap().alpha();
            let b = sh.pm.pixel((w - 1 - x) as u32, h as u32 / 2).unwrap().alpha();
            assert_eq!(a, b, "asymmetry at x={x}");
        }
        assert_eq!(sh.pm.pixel(0, 0).unwrap().alpha(), 0);
        assert_eq!(sh.pm.pixel(w as u32 - 1, h as u32 - 1).unwrap().alpha(), 0);
    }

    #[test]
    fn full_card_renders_cyrillic_text_translucent_bubble_and_break_card() {
        let ctx = new_headless_context();
        let theme = Theme::new(ColorScheme::baseline(false), false);
        apply_theme_to_context(&ctx, theme);
        let mut warm = ctx.run_ui(egui::RawInput::default(), |_| {});
        warm.textures_delta.clear();

        let mon = ([0, 0, 1920, 1080], 1.5);
        for (card, serial, is_nope) in [
            (nope_card("Не-а", "Telegram — после учёбы", 3000), 1u64, true),
            (break_card("Перерыв", "Математика, часть 1 из 2 сделана. Отдых 5 мин", 5200), 2u64, false),
        ] {
            let mut st = PassiveState { monitor: Some(mon), ..Default::default() };
            st.apply_card(card.clone(), serial, 0.0);
            let lay = build_layout(&ctx, &card, &theme, mon.1);
            assert_eq!(lay.is_nope, is_nope);
            assert!(lay.title.pm.is_some());

            let baked = bake_card_background(lay.size, lay.is_nope, &theme.scheme, mon.1).expect("baked bg");
            assert_eq!(baked.pm.pixel(0, 0).unwrap().alpha(), 0);
            let center_alpha = baked.pm.pixel(baked.pm.width() / 2, baked.pm.height() / 2).unwrap().alpha();
            if is_nope {
                assert!((235..=245).contains(&center_alpha), "expected ~94% alpha, got {center_alpha}");
            } else {
                assert!((240..=250).contains(&center_alpha), "expected ~96% alpha, got {center_alpha}");
            }
            for p in baked.pm.pixels() {
                assert!(p.red() <= p.alpha() && p.green() <= p.alpha() && p.blue() <= p.alpha());
            }
            let title_pm = lay.title.pm.as_ref().expect("title pixmap");
            for p in title_pm.pixels() {
                assert!(p.red() <= p.alpha() && p.green() <= p.alpha() && p.blue() <= p.alpha());
            }
        }
    }

    #[test]
    fn quad_transforms_apply_bubble_spring_tilt_scale_and_premul_tint() {
        let ctx = new_headless_context();
        let theme = Theme::new(ColorScheme::baseline(false), false);
        apply_theme_to_context(&ctx, theme);
        let mut warm = ctx.run_ui(egui::RawInput::default(), |_| {});
        warm.textures_delta.clear();

        let mon = ([0, 0, 1920, 1080], 1.5);
        let card = nope_card("Не-а", "Telegram — после учёбы", 3000);
        let mut st = PassiveState { monitor: Some(mon), ..Default::default() };
        st.apply_card(card.clone(), 1, 10.0);
        let lay = build_layout(&ctx, &card, &theme, mon.1);
        let rect = window_rect_px(lay.size, lay.is_nope, mon);
        let win_px = [rect[2] as u32, rect[3] as u32];
        let baked = bake_card_background(lay.size, lay.is_nope, &theme.scheme, mon.1).expect("bg");
        let m = CardTexMetrics {
            bg_size_dp: vec2(baked.pm.width() as f32 / mon.1, baked.pm.height() as f32 / mon.1),
            bg_pad_dp: vec2(baked.pad_x_dp, baked.pad_y_dp),
            bg_offset_y_dp: baked.offset_y_dp,
            doodle_size_dp: Some(BUBBLE_ART),
            title_tex_dp: lay.title.pm.as_ref().map(|pm| galley_metrics_dp(&lay.title, [pm.width(), pm.height()], mon.1)),
            sub_tex_dp: lay.sub.as_ref().and_then(|g| g.pm.as_ref().map(|pm| galley_metrics_dp(g, [pm.width(), pm.height()], mon.1))),
            prev_tex_dp: None,
        };

        // At t = 0.05 s: bubble_spring < 1, scale < 1, negative tilt (-8° * (1 - p)), and premultiplied white-alpha tint.
        let t_early = 0.05;
        let p_early = bubble_spring(t_early);
        let expected_scale = 0.4 + 0.6 * p_early;
        let expected_a = (p_early.clamp(0.0, 1.0) * 255.0).round() as u8;
        let quads_early = compute_card_quads(&st, &lay, &m, win_px, &theme, 10.0 + t_early);
        let bg_early = quads_early.iter().find(|q| q.slot == QuadSlot::Bg).expect("bg quad");
        let v = bg_early.verts;
        // Negative angle tilts top-right up (smaller y) compared to top-left!
        assert!(v[1].pos.y < v[0].pos.y, "expected -8 deg tilt, got tl={:?} tr={:?}", v[0].pos, v[1].pos);
        let edge_w = (v[1].pos - v[0].pos).length();
        assert!((edge_w - m.bg_size_dp.x * expected_scale).abs() < 0.05);
        assert_eq!(v[0].color, Color32::from_white_alpha(expected_a));
        assert_eq!(v[0].color.to_array(), [expected_a; 4]);

        // At settled t = 1.0 s: full scale, zero rotation, opaque white tint, and pixel-snapped edges.
        let quads_rest = compute_card_quads(&st, &lay, &m, win_px, &theme, 11.0);
        assert_eq!(quads_rest.len(), 4);
        let bg_rest = quads_rest.iter().find(|q| q.slot == QuadSlot::Bg).expect("bg rest");
        let vr = bg_rest.verts;
        assert!((vr[1].pos.y - vr[0].pos.y).abs() < 1e-4);
        assert!((vr[1].pos.x - vr[0].pos.x - m.bg_size_dp.x).abs() < 0.05);
        assert_eq!(vr[0].color, Color32::WHITE);

        // Top-card break notice slides down cleanly from negative dy without rotation.
        let bcard = break_card("Перерыв", "Отдых 5 мин", 5000);
        let mut bst = PassiveState { monitor: Some(mon), ..Default::default() };
        bst.apply_card(bcard.clone(), 2, 20.0);
        let blay = build_layout(&ctx, &bcard, &theme, mon.1);
        let brect = window_rect_px(blay.size, blay.is_nope, mon);
        let bbaked = bake_card_background(blay.size, blay.is_nope, &theme.scheme, mon.1).expect("bbg");
        let bm = CardTexMetrics {
            bg_size_dp: vec2(bbaked.pm.width() as f32 / mon.1, bbaked.pm.height() as f32 / mon.1),
            bg_pad_dp: vec2(bbaked.pad_x_dp, bbaked.pad_y_dp),
            bg_offset_y_dp: bbaked.offset_y_dp,
            doodle_size_dp: Some(TOP_ART),
            title_tex_dp: blay.title.pm.as_ref().map(|pm| galley_metrics_dp(&blay.title, [pm.width(), pm.height()], mon.1)),
            sub_tex_dp: blay.sub.as_ref().and_then(|g| g.pm.as_ref().map(|pm| galley_metrics_dp(g, [pm.width(), pm.height()], mon.1))),
            prev_tex_dp: None,
        };
        let b_early = compute_card_quads(&bst, &blay, &bm, [brect[2] as u32, brect[3] as u32], &theme, 20.05);
        let b_rest = compute_card_quads(&bst, &blay, &bm, [brect[2] as u32, brect[3] as u32], &theme, 21.5);
        let y_early = b_early.iter().find(|q| q.slot == QuadSlot::Bg).unwrap().verts[0].pos.y;
        let y_rest = b_rest.iter().find(|q| q.slot == QuadSlot::Bg).unwrap().verts[0].pos.y;
        assert!(y_early < y_rest, "expected drop-in from above: early={y_early} rest={y_rest}");
    }

    #[cfg(windows)]
    #[test]
    #[allow(unsafe_code)]
    fn win32_dcomp_popup_window_styles_and_present_work_while_hidden() {
        use windows_sys::Win32::Graphics::Gdi::{CreateRectRgn, DeleteObject, GetWindowRgn};
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            DestroyWindow, GWL_EXSTYLE, GWL_STYLE, GetWindowLongW, HTTRANSPARENT, IsWindowVisible, MA_NOACTIVATE, SendMessageW, WM_MOUSEACTIVATE, WM_NCHITTEST, WS_EX_APPWINDOW,
            WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
        };

        use crate::dcomp::{DCompDevice, DCompTarget};

        let hwnd = super::win::create_popup_window();
        assert!(!hwnd.is_null());
        assert_eq!(unsafe { IsWindowVisible(hwnd) }, 0);

        let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
        let ex = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
        assert_ne!(style & WS_POPUP, 0);
        assert_eq!(ex & (WS_EX_APPWINDOW | WS_EX_LAYERED), 0);
        let want_ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        assert_eq!(ex & want_ex, want_ex);

        assert_eq!(unsafe { SendMessageW(hwnd, WM_NCHITTEST, 0, 0) }, HTTRANSPARENT as isize);
        assert_eq!(unsafe { SendMessageW(hwnd, WM_MOUSEACTIVATE, 0, 0) }, MA_NOACTIVATE as isize);

        let rgn = unsafe { CreateRectRgn(0, 0, 1, 1) };
        assert_eq!(unsafe { GetWindowRgn(hwnd, rgn) }, 0);
        unsafe { DeleteObject(rgn as _) };

        let dev = DCompDevice::new().expect("DCompDevice::new");
        let mut target = DCompTarget::new(&dev, hwnd, 64, 64).expect("DCompTarget::new");

        let ctx = new_headless_context();
        let theme = Theme::new(ColorScheme::baseline(false), false);
        apply_theme_to_context(&ctx, theme);
        let mut warm = ctx.run_ui(egui::RawInput::default(), |_| {});
        warm.textures_delta.clear();

        let mon = ([0, 0, 1920, 1080], 1.5);
        let card = nope_card("Не-а", "Telegram — после учёбы", 3000);
        let mut st = PassiveState { monitor: Some(mon), ..Default::default() };
        st.apply_card(card.clone(), 1, 0.0);
        let lay = build_layout(&ctx, &card, &theme, mon.1);
        let rect = window_rect_px(lay.size, lay.is_nope, mon);
        let (w, h) = (rect[2] as u32, rect[3] as u32);
        target.resize(&dev, w, h).expect("resize");

        let baked = bake_card_background(lay.size, lay.is_nope, &theme.scheme, mon.1).expect("baked bg");
        let bg_tex = dev.upload_premul_rgba(baked.pm.width(), baked.pm.height(), baked.pm.data()).expect("upload bg");
        let title_pm = lay.title.pm.as_ref().expect("title pm");
        let title_tex = dev.upload_premul_rgba(title_pm.width(), title_pm.height(), title_pm.data()).expect("upload title");
        let art_px = (BUBBLE_ART * mon.1).round() as u32;
        let d_pm = st.doodle.as_mut().unwrap().pixmap_at(art_px, 0.5, &theme.scheme, false).expect("doodle pm");
        let mut d_tex = dev.upload_premul_rgba(art_px, art_px, d_pm.data()).expect("upload doodle");
        let d_pm2 = st.doodle.as_mut().unwrap().pixmap_at(art_px, 0.55, &theme.scheme, false).expect("doodle pm2");
        d_tex.update_premul_rgba(&dev, None, art_px, art_px, d_pm2.data()).expect("update doodle");

        let m = CardTexMetrics {
            bg_size_dp: vec2(bg_tex.size[0] as f32 / mon.1, bg_tex.size[1] as f32 / mon.1),
            bg_pad_dp: vec2(baked.pad_x_dp, baked.pad_y_dp),
            bg_offset_y_dp: baked.offset_y_dp,
            doodle_size_dp: Some(d_tex.size[0] as f32 / mon.1),
            title_tex_dp: Some(galley_metrics_dp(&lay.title, title_tex.size, mon.1)),
            sub_tex_dp: None,
            prev_tex_dp: None,
        };
        let specs = compute_card_quads(&st, &lay, &m, target.size_px(), &theme, 0.55);
        let quads: Vec<_> = specs
            .iter()
            .filter_map(|sp| match sp.slot {
                QuadSlot::Bg => Some((&bg_tex, sp.verts)),
                QuadSlot::Doodle => Some((&d_tex, sp.verts)),
                QuadSlot::Title => Some((&title_tex, sp.verts)),
                _ => None,
            })
            .collect();
        assert_eq!(quads.len(), 3);

        target.begin_frame(&dev, [0.0; 4]);
        dev.draw_quads(&target, mon.1, &quads);
        let _ = target.present(&dev, false);
        assert!(!dev.is_device_lost());
        assert_eq!(unsafe { IsWindowVisible(hwnd) }, 0);
        assert_ne!(unsafe { DestroyWindow(hwnd) }, 0);
    }
}
