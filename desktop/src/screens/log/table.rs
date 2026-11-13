//! A plain table as the web UI's `table.t`: a header in small bold muted letters, rows with a
//! line between them, an optional footer without lines. Cells sit in the middle of their row;
//! number columns are right-aligned. The table takes the whole width and shares what its
//! columns don't need between them, as a browser does; when the width is short the first
//! column wraps.

use egui::{Color32, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use nikgob_md3e::components::tooltip;
use nikgob_md3e::{Icon, Theme, TypeRole, TypeStyle};

use super::seg::{strong, text, Text};

/// Inside a cell, each side.
const PAD_X: f32 = 12.0;
const PAD_HEAD: f32 = 8.0;
const PAD_BODY: f32 = 12.0;
const ICON: f32 = 18.0;
const GAP: f32 = 4.0;
/// A note under a block's name wraps at this width (`max-width: 260px`).
const SUB_MAX: f32 = 260.0;
/// The first column wraps down to this when the table is short of room.
const FIRST_MIN: f32 = 140.0;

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
    /// The least part of the table's width a column takes (`width: 9%`).
    share: Vec<f32>,
    head: Vec<Cell>,
    rows: Vec<Vec<Cell>>,
    foot: Option<Vec<Cell>>,
}

/// A cell laid out for a column width.
struct Laid {
    text: Text,
    sub: Option<Text>,
    height: f32,
}

impl Table {
    /// `right`: which columns are aligned to the right (numbers).
    pub fn new(id_salt: impl egui::AsId, head: Vec<Cell>, right: &[bool]) -> Self {
        Self { id: egui::Id::new(id_salt), share: vec![0.0; right.len()], right: right.to_vec(), head, rows: vec![], foot: None }
    }

    /// Every column but the first takes at least `frac` of the table's width.
    pub fn share_rest(mut self, frac: f32) -> Self {
        for s in self.share.iter_mut().skip(1) {
            *s = frac;
        }
        self
    }

    pub fn row(&mut self, cells: Vec<Cell>) {
        self.rows.push(cells);
    }

    pub fn foot(&mut self, cells: Vec<Cell>) {
        self.foot = Some(cells);
    }

    fn text_style(kind: Kind, cell: &Cell) -> TypeStyle {
        match kind {
            Kind::Head => strong(TypeRole::LabelMedium),
            // `table.t`: 14/20 without the body's letter spacing; `<b>` is 600.
            Kind::Body => TypeStyle { tracking: 0.0, weight: if cell.strong { 600 } else { 400 }, ..TypeRole::BodyMedium.style() },
        }
    }

    fn sub_style(kind: Kind) -> TypeStyle {
        match kind {
            Kind::Head => strong(TypeRole::LabelMedium),
            Kind::Body => TypeRole::BodySmall.style(),
        }
    }

    fn color(ui: &Ui, kind: Kind, cell: &Cell) -> Color32 {
        let s = Theme::get(ui.ctx()).scheme;
        cell.color.unwrap_or(if kind == Kind::Head { s.on_surface_variant } else { s.on_surface })
    }

    fn all_rows(&self) -> impl Iterator<Item = (Kind, &Vec<Cell>)> {
        std::iter::once((Kind::Head, &self.head)).chain(self.rows.iter().map(|r| (Kind::Body, r))).chain(self.foot.iter().map(|r| (Kind::Body, r)))
    }

    /// The width each column's content needs on one line (a note wraps at its limit).
    fn natural(&self, ui: &Ui) -> Vec<f32> {
        let n = self.right.len();
        let mut w = vec![0.0f32; n];
        for (kind, row) in self.all_rows() {
            for (i, cell) in row.iter().enumerate().take(n) {
                let mut cw = text(ui, Self::text_style(kind, cell), cell.text.clone(), Color32::PLACEHOLDER, f32::INFINITY).size().x;
                if let Some(sub) = &cell.sub {
                    let sw = text(ui, Self::sub_style(kind), sub.clone(), Color32::PLACEHOLDER, f32::INFINITY).size().x;
                    cw = cw.max(if kind == Kind::Body && i == 0 { sw.min(SUB_MAX) } else { sw });
                }
                if cell.icon.is_some() {
                    cw = if self.right[i] { cw.max(ICON) } else { cw + GAP + ICON };
                }
                w[i] = w[i].max(cw.ceil() + PAD_X * 2.0);
            }
        }
        w
    }

    /// The least width the table fits in: its first column wrapped down to a few words.
    fn least_width(&self, ui: &Ui) -> f32 {
        let w = self.natural(ui);
        w[0].min(FIRST_MIN) + w[1..].iter().sum::<f32>()
    }

    /// Column widths for a table `total` wide.
    fn widths(&self, ui: &Ui, total: f32) -> Vec<f32> {
        let mut w = self.natural(ui);
        for (i, s) in self.share.iter().enumerate() {
            w[i] = w[i].max(total * s);
        }
        let sum: f32 = w.iter().sum();
        if sum <= total {
            if self.share.iter().any(|s| *s > 0.0) {
                // Fixed shares: the first column takes the rest.
                w[0] += total - sum;
            } else {
                // Auto layout: the room left goes to every column by its width.
                let k = total / sum;
                w.iter_mut().for_each(|x| *x *= k);
            }
        } else {
            // Short of room: the first column wraps, down to a few words.
            let others: f32 = w[1..].iter().sum();
            w[0] = (total - others).max(w[0].min(FIRST_MIN));
        }
        w
    }

    /// The table across the width; narrower than it fits, it scrolls sideways.
    pub fn show(self, ui: &mut Ui) {
        let width = ui.available_width();
        let least = self.least_width(ui);
        if least > width {
            let id = self.id.with("x");
            egui::ScrollArea::horizontal().id_salt(id).show(ui, |ui| self.show_width(ui, least));
        } else {
            self.show_width(ui, width);
        }
    }

    /// The table `width` wide.
    fn show_width(self, ui: &mut Ui, width: f32) {
        let s = Theme::get(ui.ctx()).scheme;
        if self.right.is_empty() {
            return;
        }
        let w = self.widths(ui, width);
        let line = Stroke::new(1.0, s.outline_variant);
        let prev = ui.spacing().item_spacing.y;
        ui.spacing_mut().item_spacing.y = 0.0;
        self.draw_row(ui, 0, &self.head, Kind::Head, &w, Some(line));
        let last = self.rows.len();
        for (i, row) in self.rows.iter().enumerate() {
            self.draw_row(ui, i + 1, row, Kind::Body, &w, (i + 1 < last).then_some(line));
        }
        if let Some(foot) = &self.foot {
            self.draw_row(ui, last + 1, foot, Kind::Body, &w, None);
        }
        // The rows went in without spacing: the one after the table is due here.
        ui.spacing_mut().item_spacing.y = prev;
        ui.add_space(prev);
    }

    fn lay(&self, ui: &Ui, kind: Kind, i: usize, cell: &Cell, width: f32) -> Laid {
        let right = self.right[i];
        let inner = (width - PAD_X * 2.0).max(1.0);
        let wrap = if right { f32::INFINITY } else if cell.icon.is_some() { (inner - GAP - ICON).max(1.0) } else { inner };
        let main = text(ui, Self::text_style(kind, cell), cell.text.clone(), Self::color(ui, kind, cell), wrap);
        let sub_w = if right { f32::INFINITY } else if kind == Kind::Body && i == 0 { inner.min(SUB_MAX) } else { inner };
        let sub_color = Theme::get(ui.ctx()).scheme.on_surface_variant;
        let sub = cell.sub.as_ref().map(|t| text(ui, Self::sub_style(kind), t.clone(), sub_color, sub_w));
        let mut height = if cell.text.is_empty() { 0.0 } else { main.size().y } + sub.as_ref().map_or(0.0, |g| g.size().y);
        if right && cell.icon.is_some() {
            height += ICON;
        }
        Laid { text: main, sub, height }
    }

    fn draw_row(&self, ui: &mut Ui, row: usize, cells: &[Cell], kind: Kind, w: &[f32], line_below: Option<Stroke>) {
        let pad_y = if kind == Kind::Head { PAD_HEAD } else { PAD_BODY };
        let laid: Vec<Laid> = cells.iter().enumerate().take(w.len()).map(|(i, c)| self.lay(ui, kind, i, c, w[i])).collect();
        // An empty row still has the height of a line of text.
        let line_h = Self::text_style(kind, &Cell::default()).line_height;
        let content_h = laid.iter().map(|l| l.height).fold(line_h, f32::max);
        let total: f32 = w.iter().sum();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(total, content_h + pad_y * 2.0), Sense::hover());
        let painter = ui.painter().clone();
        if let Some(stroke) = line_below {
            painter.hline(rect.x_range(), rect.bottom() - 0.5, stroke);
        }
        let mut x = rect.left();
        for (i, (cell, l)) in cells.iter().zip(&laid).enumerate() {
            let right = self.right[i];
            let col = Rect::from_min_size(Pos2::new(x, rect.top()), Vec2::new(w[i], rect.height()));
            let inner = col.shrink2(Vec2::new(PAD_X, 0.0));
            // Middle of the row, as `vertical-align: middle`.
            let mut y = rect.center().y - l.height / 2.0;
            if !cell.text.is_empty() {
                let tx = if right { inner.right() - l.text.size().x } else { inner.left() };
                l.text.paint(&painter, Pos2::new(tx, y), Color32::PLACEHOLDER);
                if let (Some((icon, tint)), false) = (cell.icon, right) {
                    // After the last line of the text, in the middle of that line.
                    let last = l.text.galley.rows.last().map_or(Rect::NOTHING, |r| r.rect());
                    let at = Pos2::new(tx + last.right() + GAP, y + last.center().y - ICON / 2.0);
                    icon.widget(false, tint, ICON).paint_at(ui, Rect::from_min_size(at, Vec2::splat(ICON)));
                }
                y += l.text.size().y;
            }
            if let Some(sub) = &l.sub {
                let sx = if right { inner.right() - sub.size().x } else { inner.left() };
                sub.paint(&painter, Pos2::new(sx, y), Color32::PLACEHOLDER);
                y += sub.size().y;
            }
            if let (Some((icon, tint)), true) = (cell.icon, right) {
                let at = Pos2::new(inner.right() - ICON, y);
                icon.widget(false, tint, ICON).paint_at(ui, Rect::from_min_size(at, Vec2::splat(ICON)));
            }
            if let Some(tip) = &cell.tip {
                let r = ui.interact(col, self.id.with((row, i)), Sense::hover());
                tooltip(r, tip, None);
            }
            x += w[i];
        }
    }
}
