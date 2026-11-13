//! Pieces the Log and Meals screens share, drawn as the web UI draws them: the outlined
//! segmented switch (`.segmented`), text in a type role, a row's state layer.

use std::sync::Arc;

use egui::text::LayoutJob;
use egui::{Color32, CornerRadius, Galley, Painter, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use nikgob_md3e::components::{anim, tooltip};
use nikgob_md3e::typography::para_shift;
use nikgob_md3e::{lerp_color, with_opacity, Icon, Theme, TypeRole, TypeStyle};

const HEIGHT: f32 = 40.0;
const PAD: f32 = 16.0;
const CHECK: f32 = 18.0;
const GAP: f32 = 8.0;

/// The web's 600 weight for titles and labels (`title-m`, `title-s`, `label-l`, `label-m`).
pub fn strong(role: TypeRole) -> TypeStyle {
    role.emphasized()
}

/// Laid-out text whose every line is as tall as its type role says (the web's line height),
/// with the letters in the middle of each line.
pub struct Text {
    pub galley: Arc<Galley>,
    shift: f32,
}

impl Text {
    pub fn size(&self) -> Vec2 {
        self.galley.size()
    }

    /// The height of one line.
    pub fn line(&self) -> f32 {
        self.galley.rows.first().map_or(self.size().y, |r| r.height())
    }

    /// Paints the text with its box's top left at `pos`; `color` fills what was laid out
    /// without a colour.
    pub fn paint(&self, painter: &Painter, pos: Pos2, color: Color32) {
        painter.galley(Pos2::new(pos.x, pos.y + self.shift), self.galley.clone(), color);
    }
}

/// `job` laid out; its lines are `style`'s line height (every section should share it).
pub fn lay(ui: &Ui, job: LayoutJob, style: TypeStyle) -> Text {
    let shift = para_shift(ui.ctx(), &style.text_format(Color32::PLACEHOLDER));
    Text { galley: ui.painter().layout_job(job), shift }
}

/// `text` in `style`, wrapped at `width` (`f32::INFINITY`: one line).
pub fn text(ui: &Ui, style: TypeStyle, text: impl Into<String>, color: Color32, width: f32) -> Text {
    let mut job = LayoutJob::single_section(text.into(), style.text_format(color));
    job.wrap.max_width = width;
    lay(ui, job, style)
}

/// `.segmented`: an outlined pill of options, the chosen one filled with a check before its
/// label. `Some(i)` when another option was clicked. Each option: its label and a tooltip.
pub fn segmented(ui: &mut Ui, id_salt: &str, options: &[(&str, Option<&str>)], selected: usize) -> Option<usize> {
    let ctx = ui.ctx().clone();
    let theme = Theme::get(&ctx);
    let (s, motion) = (theme.scheme, theme.motion);
    let id = ui.id().with(("cm-seg", id_salt));
    let style = strong(TypeRole::LabelLarge);
    let labels: Vec<Text> = options.iter().map(|(l, _)| text(ui, style, *l, Color32::PLACEHOLDER, f32::INFINITY)).collect();
    // The check slides in on the chosen option, widening it.
    let shown: Vec<f32> = (0..options.len()).map(|i| anim::fraction(&ctx, id.with(("ck", i)), if i == selected { 1.0 } else { 0.0 }, motion.fast_spatial).max(0.0)).collect();
    let widths: Vec<f32> = labels.iter().zip(&shown).map(|(g, k)| PAD * 2.0 + g.size().x + k * (CHECK + GAP)).collect();
    let total: f32 = widths.iter().sum();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(total, HEIGHT), Sense::hover());
    let painter = ui.painter_at(rect.expand(1.0));
    let r = (HEIGHT / 2.0) as u8;
    let mut out = None;
    let mut x = rect.left();
    let n = options.len();
    for (i, ((label, w), k)) in labels.iter().zip(&widths).zip(&shown).enumerate() {
        let seg = Rect::from_min_size(Pos2::new(x, rect.top()), Vec2::new(*w, HEIGHT));
        let resp = ui.interact(seg, id.with(i), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let resp = match options[i].1 {
            Some(t) => tooltip(resp, t, None),
            None => resp,
        };
        if resp.clicked() && i != selected {
            out = Some(i);
        }
        let (first, last) = (if i == 0 { r } else { 0 }, if i + 1 == n { r } else { 0 });
        let corners = CornerRadius { nw: first, sw: first, ne: last, se: last };
        let on = anim::fraction(&ctx, id.with(("on", i)), if i == selected { 1.0 } else { 0.0 }, motion.fast_effects).clamp(0.0, 1.0);
        if on > 0.0 {
            painter.rect_filled(seg, corners, with_opacity(s.secondary_container, on));
        }
        let fg = lerp_color(s.on_surface, s.on_secondary_container, on);
        state_layer(ui, &resp, seg, corners, fg);
        let k = k.clamp(0.0, 1.0);
        let mut tx = seg.left() + PAD;
        if k > 0.01 {
            let size = CHECK * k;
            let c = Pos2::new(tx + size / 2.0, seg.center().y);
            Icon::Check.widget(false, with_opacity(fg, k), size).paint_at(ui, Rect::from_center_size(c, Vec2::splat(size)));
        }
        tx += k * (CHECK + GAP);
        label.paint(&painter, Pos2::new(tx, seg.center().y - label.size().y / 2.0), fg);
        if i > 0 {
            painter.vline(seg.left(), rect.y_range(), Stroke::new(1.0, s.outline));
        }
        x += w;
    }
    painter.rect_stroke(rect, CornerRadius::same(r), Stroke::new(1.0, s.outline), egui::StrokeKind::Inside);
    out
}

/// The hover and press layer of a clickable thing (`.interactive`), fading in and out.
pub fn state_layer(ui: &Ui, resp: &egui::Response, rect: Rect, radius: CornerRadius, color: Color32) {
    let target = if resp.is_pointer_button_down_on() { 0.10 } else if resp.hovered() { 0.08 } else { 0.0 };
    let motion = Theme::get(ui.ctx()).motion;
    let a = anim::fraction(ui.ctx(), resp.id.with("layer"), target, motion.fast_effects);
    if a > 0.001 {
        ui.painter().rect_filled(rect, radius, with_opacity(color, a));
    }
}
