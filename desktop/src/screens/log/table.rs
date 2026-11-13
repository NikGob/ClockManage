//! A plain table (the web UI's `.t`): a header, rows, an optional footer. The first column
//! takes the width the others leave and wraps; the others fit their widest cell.

use std::sync::Arc;

use egui::{Color32, Galley, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use nikgob_md3e::components::tooltip;
use nikgob_md3e::{Icon, Theme, TypeRole};

const PAD_X: f32 = 12.0;
const PAD_Y: f32 = 8.0;
const ICON: f32 = 18.0;
const GAP: f32 = 4.0;

/// One cell: its text, a muted line under it, an icon, a colour, a hint on hover.
#[derive(Clone, Default)]
pub struct Cell {
    text: String,
    sub: Option<String>,
    icon: Option<(Icon, Color32)>,
    color: Option<Color32>,
    strong: bool,
    tip: Option<String>,
}

impl Cell {
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into(), ..Self::default() }
    }

    pub fn empty() -> Self {
        Self::default()
    }

    /// A smaller muted line under the text (a block's note, a weekday's date).
    pub fn sub(mut self, sub: Option<String>) -> Self {
        self.sub = sub.filter(|s| !s.is_empty());
        self
    }

    /// After the text in a left column, under it in a right one.
    pub fn icon(mut self, icon: Icon, tint: Color32) -> Self {
        self.icon = Some((icon, tint));
        self
    }

    pub fn color(mut self, color: Color32) -> Self {
        self.color = Some(color);
        self
    }

    pub fn strong(mut self) -> Self {
        self.strong = true;
        self
    }

    pub fn tip(mut self, tip: impl Into<String>) -> Self {
        self.tip = Some(tip.into());
        self
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Head,
    Body,
}

pub struct Table {
    id: egui::Id,
    right: Vec<bool>,
    head: Vec<Cell>,
    rows: Vec<Vec<Cell>>,
    foot: Option<Vec<Cell>>,
}

impl Table {
    /// `right`: which columns are aligned to the right (numbers).
    pub fn new(id_salt: impl egui::AsId, head: Vec<Cell>, right: &[bool]) -> Self {
        Self { id: egui::Id::new(id_salt), right: right.to_vec(), head, rows: vec![], foot: None }
    }

    pub fn row(&mut self, cells: Vec<Cell>) {
        self.rows.push(cells);
    }

    pub fn foot(&mut self, cells: Vec<Cell>) {
        self.foot = Some(cells);
    }

    /// The width the table needs without wrapping its first column.
    pub fn natural_width(&self, ui: &Ui) -> f32 {
        self.widths(ui).iter().sum::<f32>() + PAD_X * (self.right.len().saturating_sub(1)) as f32
    }

    fn style(ui: &Ui, kind: Kind, cell: &Cell) -> (egui::FontId, Color32) {
        let s = Theme::get(ui.ctx()).scheme;
        let (role, color) = match kind {
            Kind::Head => (TypeRole::LabelLarge, s.on_surface_variant),
            Kind::Body if cell.strong => (TypeRole::TitleSmall, s.on_surface),
            Kind::Body => (TypeRole::BodyMedium, s.on_surface),
        };
        (role.font_id(), cell.color.unwrap_or(color))
    }

    fn widths(&self, ui: &Ui) -> Vec<f32> {
        let n = self.right.len();
        let mut w = vec![0.0f32; n];
        let painter = ui.painter();
        let s = Theme::get(ui.ctx()).scheme;
        let all = std::iter::once((Kind::Head, &self.head)).chain(self.rows.iter().map(|r| (Kind::Body, r))).chain(self.foot.iter().map(|r| (Kind::Body, r)));
        for (kind, row) in all {
            for (i, cell) in row.iter().enumerate().take(n) {
                let (font, color) = Self::style(ui, kind, cell);
                let mut cw = painter.layout_no_wrap(cell.text.clone(), font, color).size().x;
                if let Some(sub) = &cell.sub {
                    cw = cw.max(painter.layout_no_wrap(sub.clone(), TypeRole::BodySmall.font_id(), s.on_surface_variant).size().x);
                }
                if cell.icon.is_some() {
                    cw = if self.right[i] { cw.max(ICON) } else { cw + GAP + ICON };
                }
                w[i] = w[i].max(cw.ceil());
            }
        }
        w
    }

    pub fn show(self, ui: &mut Ui) {
        let s = Theme::get(ui.ctx()).scheme;
        let n = self.right.len();
        if n == 0 {
            return;
        }
        let mut w = self.widths(ui);
        // The first column fills what the others leave (and wraps when that is little).
        let others: f32 = w[1..].iter().sum::<f32>() + PAD_X * (n - 1) as f32;
        w[0] = (ui.available_width() - others).max(w[0].min(120.0)).max(48.0);
        let total = w.iter().sum::<f32>() + PAD_X * (n - 1) as f32;
        let line = Stroke::new(1.0, s.outline_variant);
        self.draw_row(ui, 0, &self.head, Kind::Head, &w, total, None);
        for (i, row) in self.rows.iter().enumerate() {
            self.draw_row(ui, i + 1, row, Kind::Body, &w, total, Some(line));
        }
        if let Some(foot) = &self.foot {
            self.draw_row(ui, self.rows.len() + 1, foot, Kind::Body, &w, total, Some(line));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_row(&self, ui: &mut Ui, row: usize, cells: &[Cell], kind: Kind, w: &[f32], total: f32, line_above: Option<Stroke>) {
        let s = Theme::get(ui.ctx()).scheme;
        let painter = ui.painter().clone();
        struct Laid {
            text: Arc<Galley>,
            sub: Option<Arc<Galley>>,
            height: f32,
        }
        let laid: Vec<Laid> = cells
            .iter()
            .enumerate()
            .take(w.len())
            .map(|(i, cell)| {
                let right = self.right[i];
                let (font, color) = Self::style(ui, kind, cell);
                let wrap = if !right && cell.icon.is_some() { w[i] - GAP - ICON } else { w[i] };
                let text = painter.layout(cell.text.clone(), font, color, wrap.max(1.0));
                let sub = cell.sub.as_ref().map(|t| painter.layout(t.clone(), TypeRole::BodySmall.font_id(), s.on_surface_variant, w[i].max(1.0)));
                let mut height = text.size().y + sub.as_ref().map_or(0.0, |g| 2.0 + g.size().y);
                if right && cell.icon.is_some() {
                    height += 2.0 + ICON;
                }
                Laid { text, sub, height }
            })
            .collect();
        let h = laid.iter().map(|l| l.height).fold(0.0, f32::max) + PAD_Y * 2.0;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(total, h), Sense::hover());
        if let Some(stroke) = line_above {
            painter.hline(rect.x_range(), rect.top(), stroke);
        }
        let mut x = rect.left();
        for (i, (cell, l)) in cells.iter().zip(&laid).enumerate() {
            let right = self.right[i];
            let col = Rect::from_min_size(Pos2::new(x, rect.top()), Vec2::new(w[i], h));
            let mut y = rect.top() + PAD_Y;
            let tx = if right { col.right() - l.text.size().x } else { col.left() };
            painter.galley(Pos2::new(tx, y), l.text.clone(), s.on_surface);
            if let (Some((icon, tint)), false) = (cell.icon, right) {
                let line_h = l.text.size().y / l.text.rows.len().max(1) as f32;
                let at = Pos2::new(tx + l.text.size().x + GAP, y + (line_h - ICON) / 2.0);
                icon.widget(false, tint, ICON).paint_at(ui, Rect::from_min_size(at, Vec2::splat(ICON)));
            }
            y += l.text.size().y;
            if let Some(sub) = &l.sub {
                y += 2.0;
                let sx = if right { col.right() - sub.size().x } else { col.left() };
                painter.galley(Pos2::new(sx, y), sub.clone(), s.on_surface_variant);
                y += sub.size().y;
            }
            if let (Some((icon, tint)), true) = (cell.icon, right) {
                let at = Pos2::new(col.right() - ICON, y + 2.0);
                icon.widget(false, tint, ICON).paint_at(ui, Rect::from_min_size(at, Vec2::splat(ICON)));
            }
            if let Some(tip) = &cell.tip {
                let r = ui.interact(col, self.id.with((row, i)), Sense::hover());
                tooltip(r, tip, None);
            }
            x += w[i] + PAD_X;
        }
    }
}
