//! Pieces the Log and Meals screens share, drawn as the web UI draws them: the outlined
//! segmented switch (`.segmented`), text in a type role, a row's state layer.

use std::sync::Arc;

use egui::text::LayoutJob;
use egui::{Color32, CornerRadius, Galley, Painter, Pos2, Rect, Ui, Vec2};
use nikgob_md3e::components::anim;
use nikgob_md3e::typography::para_shift;
use nikgob_md3e::{with_opacity, Theme, TypeRole, TypeStyle};

use crate::screens::segmented::Part;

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
    let id = ui.id().with(("cm-seg", id_salt));
    let parts: Vec<Part<'_>> = options.iter().map(|(l, t)| Part::new(l).tip(*t)).collect();
    crate::screens::segmented::segmented(ui, id, &parts, selected)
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
