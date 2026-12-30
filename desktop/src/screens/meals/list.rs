//! The shopping list, two ways: by store (the main one with its products as tiles, every other a
//! row, one store open at a time) and by food group.

use std::sync::Arc;

use clockmanage_backend::meals::{self, MealsView};
use clockmanage_backend::Shared;
use clockmanage_core::i18n::tr;
use clockmanage_core::meals::{has, GroceryList, Item, Mark, Store};
use clockmanage_core::tr;
use egui::text::LayoutJob;
use egui::{pos2, vec2, Color32, Context, CornerRadius, Id, Key, PointerButton, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, UiBuilder, Vec2, WidgetInfo, WidgetType};
use nikgob_md3e::components::{paint, tooltip, Button, Menu, MenuItem, Radii, Size, Style};
use nikgob_md3e::{ColorScheme, Icon, Theme, TypeStyle};

use super::money::money;
use super::{divider, open, para, D_STYLE};
use crate::app::{Ctx, Undo};
use crate::screens::log::seg::{lay, state_layer, text, Text};
use crate::screens::settings::tip;
use crate::widgets;

/// The list's width at most, and from where a store's products stand beside its name.
pub const WIDTH: f32 = 1120.0;
const WIDE: f32 = 860.0;
/// Narrower than this, "Open store" goes under the store.
const SMALL: f32 = 440.0;
/// The column of the stores' names, the chevron and what is right of it.
const WHO: f32 = 244.0;
const CHEVRON: f32 = 40.0;
const END: f32 = 8.0;
const PAD: f32 = 16.0;
const RADIUS: u8 = 24;
/// A product in a row: its photo, the room around it and the gap to its name.
const SHOT: f32 = 40.0;
const FOOD_PAD: f32 = 6.0;
const FOOD_GAP: f32 = 10.0;
/// The button that copies a name.
const COPY: f32 = 22.0;

const NAME: TypeStyle = TypeStyle::new(14.0, 20.0, 600, 0.0);
const TITLE: TypeStyle = TypeStyle::new(18.0, 24.0, 500, 0.0);
const FACTS: TypeStyle = TypeStyle::new(13.0, 18.0, 400, 0.0);
const FOOD: TypeStyle = TypeStyle::new(14.0, 17.0, 400, 0.0);
const TAG: TypeStyle = TypeStyle::new(11.0, 16.0, 500, 0.3);

#[derive(Default)]
pub struct List {
    /// The store open in place (its slug).
    open: Option<String>,
    /// The store just opened or closed, and where its top was: it stays there while what is above
    /// it changes its height (`None`: it is there again, and only has to show whole).
    hold: Option<(String, Option<f32>)>,
    /// Where the open store stood in the last frame: fresh delivery times put the stores in
    /// another order around it.
    stood: Option<f32>,
    /// How far the list has to scroll for either, before it is drawn again.
    pub shift: Option<f32>,
    /// It is still on its way there.
    pub gliding: bool,
}

/// What every piece of the list needs.
struct Look<'a, 'b> {
    c: &'a Ctx<'b>,
    st: &'a MealsView,
    list: &'a GroceryList,
    s: ColorScheme,
    /// The list is about to scroll (`List::shift`): nothing else moves it.
    moving: bool,
}

impl List {
    pub fn by_store(&mut self, ui: &mut Ui, c: &Ctx<'_>, st: &MealsView, list: &GroceryList) {
        let look = Look { c, st, list, s: Theme::get(ui.ctx()).scheme, moving: matches!(self.hold, Some((_, Some(_)))) };
        let open = self.open.take().filter(|slug| list.stores.iter().any(|s| s.slug == *slug));
        let main = usize::from(!list.stores.is_empty());
        let special = list.stores[main..].iter().take_while(|s| s.special).count();
        let (whole, why) = if st.covers_diet {
            (tr("meals_all_in_one_order"), tr("meals_covers_the_whole_diet"))
        } else {
            (tr("meals_the_main_store"), tr("meals_most_of_the_diet_in_one"))
        };
        let parts = [
            (whole, why, &list.stores[..main]),
            (tr("meals_special_shops"), tr("meals_for_a_change_soonest_first"), &list.stores[main..main + special]),
            (tr("meals_everyday_stores"), tr("meals_a_small_order_soonest_first"), &list.stores[main + special..]),
        ];
        // The store pressed, or the open one on Esc, and where its top is.
        let (mut pressed, mut open_top) = (None, 0.0);
        let (start, stood) = (ui.cursor().top(), self.stood.take());
        for (i, (title, why, stores)) in parts.into_iter().enumerate().filter(|(_, p)| !p.2.is_empty()) {
            heading(ui, &look.s, title, why);
            surface(ui, look.s.surface_container_low, |ui| {
                for (n, store) in stores.iter().enumerate() {
                    if n > 0 {
                        divider(ui);
                    }
                    let top = ui.cursor().top();
                    let is_open = open.as_ref() == Some(&store.slug);
                    let radius = corners(n == 0, n + 1 == stores.len());
                    let press = if is_open {
                        open_top = top;
                        self.stood = Some(top - start);
                        if let (None, Some(was)) = (&self.hold, stood)
                            && was != top - start
                        {
                            self.shift = Some(top - start - was);
                            ui.ctx().request_discard("the shopping list keeps the open store in place");
                        }
                        look.opened(ui, store, radius)
                    } else if i == 0 {
                        look.main(ui, store, radius, open.is_none())
                    } else {
                        look.line(ui, store)
                    };
                    // The second click of a double click would close what the first one opened.
                    if press && !ui.input(|i| i.pointer.button_double_clicked(PointerButton::Primary)) {
                        pressed = Some((store.slug.clone(), top));
                    }
                    self.settle(ui, store, Rect::from_min_max(pos2(ui.min_rect().left(), top), pos2(ui.min_rect().right(), ui.cursor().top())));
                }
            });
        }
        // An open menu takes the key first.
        if let Some(slug) = &open
            && ui.input(|i| i.key_pressed(Key::Escape))
        {
            ui.memory_mut(|m| m.request_focus(store_id(slug)));
            pressed = Some((slug.clone(), open_top));
        }
        self.open = open;
        if let Some((slug, top)) = pressed {
            self.open = (self.open.as_ref() != Some(&slug)).then(|| slug.clone());
            self.hold = Some((slug, Some(top)));
            ui.ctx().request_repaint();
        }
        skipped(ui, st);
    }

    /// The store opened or closed in the last frame stays under the pointer, then shows whole.
    fn settle(&mut self, ui: &Ui, store: &Store, rect: Rect) {
        let Some((_, was)) = self.hold.take_if(|(slug, _)| *slug == store.slug) else { return };
        match was {
            Some(top) => {
                self.shift = Some(rect.top() - top);
                self.hold = Some((store.slug.clone(), None));
                ui.ctx().request_discard("the shopping list keeps the pressed store in place");
            }
            None if self.gliding => self.hold = Some((store.slug.clone(), None)),
            None => ui.scroll_to_rect(rect, None),
        }
    }
}

/// The same products by food group, the soonest store first.
pub fn by_food(ui: &mut Ui, c: &Ctx<'_>, st: &MealsView, list: &GroceryList) {
    const SIDE: f32 = 164.0;
    const GRID: f32 = 4.0;
    let look = Look { c, st, list, s: Theme::get(ui.ctx()).scheme, moving: false };
    let s = look.s;
    let full = ui.available_width();
    let wide = full >= WIDE;
    let mut stores: Vec<&Store> = list.stores.iter().collect();
    stores.sort_by_key(|s| soonest(s));
    for g in &list.groups {
        let foods: Vec<(&Store, &Item)> = stores.iter().flat_map(|s| s.items.iter().filter(|i| i.group == g.name).map(move |i| (*s, i))).collect();
        if foods.is_empty() {
            continue;
        }
        let side_w = if wide { SIDE } else { full - PAD * 2.0 };
        let name = text(ui, TypeStyle::new(16.0, 22.0, 500, 0.0), &g.name, s.on_surface, side_w);
        let why = text(ui, FACTS, &g.why, s.on_surface_variant, side_w);
        let why_h = if g.why.is_empty() { 0.0 } else { why.size().y };
        let side_h = name.size().y + why_h;

        let card_w = if wide { full - SIDE - PAD } else { full };
        let cols = if wide { 4 } else { (((card_w - GRID * 2.0) / 150.0) as usize).max(1) };
        let cell = ((card_w - GRID * 2.0) / cols as f32).floor();
        let texts: Vec<[Text; 3]> = foods
            .iter()
            .map(|(store, item)| {
                let small = TypeStyle::new(12.0, 16.0, 400, 0.0);
                let line = |t: &str| clamp(ui, small, t, "", s.on_surface_variant, food_width(cell), 2);
                [look.name(ui, TypeStyle::new(14.0, 18.0, 600, 0.0), item, store.closed, food_width(cell)), line(&store.name), line(&time(store))]
            })
            .collect();
        let heights: Vec<f32> = texts.chunks(cols).map(|row| row.iter().map(|t| food_height(t)).fold(0.0, f32::max)).collect();
        let card_h = heights.iter().sum::<f32>() + GRID * 2.0;

        ui.add_space(12.0);
        let height = if wide { card_h.max(12.0 + side_h) } else { 6.0 + side_h + 6.0 + card_h };
        let (rect, _) = ui.allocate_exact_size(vec2(full, height), Sense::hover());
        let at = rect.min + if wide { vec2(0.0, 12.0) } else { vec2(PAD, 6.0) };
        name.paint(ui.painter(), at, s.on_surface);
        if !g.why.is_empty() {
            why.paint(ui.painter(), at + vec2(0.0, name.size().y), s.on_surface_variant);
        }
        let card = Rect::from_min_size(if wide { pos2(rect.right() - card_w, rect.top()) } else { pos2(rect.left(), rect.bottom() - card_h) }, vec2(card_w, card_h));
        ui.painter().rect_filled(card, CornerRadius::same(RADIUS), s.surface_container_low);
        let mut y = card.top() + GRID;
        for (row, h) in heights.iter().enumerate() {
            for col in 0..cols {
                let n = row * cols + col;
                let Some((store, item)) = foods.get(n) else { break };
                look.food(ui, Rect::from_min_size(pos2(card.left() + GRID + cell * col as f32, y), vec2(cell, *h)), store, item, &texts[n]);
            }
            y += h;
        }
    }
    skipped(ui, st);
}

impl Look<'_, '_> {
    fn home(&self, item: &Item) -> bool {
        has(&self.st.have, &item.name)
    }

    /// A product's name in two lines at most, "×3" after it. At home or in a closed store it is
    /// fainter.
    fn name(&self, ui: &Ui, style: TypeStyle, item: &Item, closed: bool, width: f32) -> Text {
        let color = if closed || self.home(item) { self.s.on_surface_variant } else { self.s.on_surface };
        clamp(ui, style, &item.name, &times(item), color, width, 2)
    }

    /// Something to press: its hover layer, its focus ring and what a screen reader says.
    fn press(&self, ui: &Ui, rect: Rect, id: Id, radius: CornerRadius, label: &str) -> Response {
        let resp = ui.interact(rect, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        state_layer(ui, &resp, rect, radius, self.s.on_surface);
        if resp.has_focus() {
            // The ring stands 5 px out: here inside the row, so nothing cuts it.
            paint::focus_ring(ui.painter(), rect.shrink(5.0), Radii::all(9.0), self.s.secondary);
        }
        if resp.gained_focus() && !self.moving {
            ui.scroll_to_rect(rect, None);
        }
        resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
        resp
    }

    /// The part of a store that opens and closes it.
    fn who(&self, ui: &Ui, rect: Rect, store: &Store, open: bool) -> Response {
        let id = store_id(&store.slug);
        let label = dots([&store.name, &facts(store)]);
        let resp = self.press(ui, rect, id, CornerRadius::same(14), &label);
        ui.ctx().accesskit_node_builder(id, |node| node.set_expanded(open));
        resp
    }

    /// Copies the store's name, painted at `at`: beside it, or over its end in a row without room.
    fn copy_store(&self, ui: &Ui, who: &Response, at: Pos2, name: Vec2, store: &Store) {
        let x = (at.x + name.x + 6.0 + COPY / 2.0).min(who.rect.right() - 2.0 - COPY / 2.0);
        if copy_button(ui, Rect::from_center_size(pos2(x, at.y + name.y / 2.0), Vec2::splat(COPY)), who) {
            copy(ui.ctx(), self.c, &store.name);
        }
    }

    /// Copies the name of the food on this photo.
    fn copy_food(&self, ui: &Ui, photo: Rect, over: &Response, item: &Item) {
        if copy_button(ui, corner(photo), over) {
            copy(ui.ctx(), self.c, &item.name);
        }
    }

    /// The chevron at the end of a store. The keyboard has the store itself for that.
    fn chevron(&self, ui: &Ui, center: Pos2, store: &Store, open: bool) -> bool {
        let icon = if open { Icon::ExpandLess } else { Icon::ExpandMore };
        let rect = Rect::from_center_size(center, vec2(CHEVRON, CHEVRON));
        round_icon(ui, rect, store_id(&store.slug).with("chevron"), icon, 24.0, Sense::CLICK, &tr!("meals_details_store", store = store.name)).clicked()
    }

    fn open_button(&self, ui: &mut Ui, at: Pos2, width: f32, store: &Store, bright: bool) {
        let button = open_store(bright).min_width(width).id_salt("open");
        let rect = Rect::from_min_size(at, vec2(button.natural_width(ui), 40.0));
        let resp = ui.new_child(UiBuilder::new().id_salt(("open-store", &store.slug)).max_rect(rect)).add(button);
        resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, format!("{}: {}", tr("meals_open_store"), store.name)));
        if resp.clicked() {
            open(ui, self.c, &store.url);
        }
    }

    /// The main store: its name and "Open store", its products as tiles beside them, or on a
    /// narrow window as small photos with the names under them.
    fn main(&self, ui: &mut Ui, store: &Store, radius: CornerRadius, bright: bool) -> bool {
        let (s, full) = (self.s, ui.available_width());
        let title_color = if store.closed { s.on_surface_variant } else { s.on_surface };
        let head = |ui: &Ui, width: f32| {
            [clamp(ui, TITLE, &store.name, "", title_color, width, 2), clamp(ui, FACTS, &facts(store), "", s.on_surface_variant, width, 2)]
        };
        let fill = |ui: &Ui, rect: Rect| ui.painter().rect_filled(rect, radius, s.surface_container);
        if full >= WIDE {
            let head = head(ui, WHO - PAD - 8.0);
            let head_h = height(&head) + 8.0;
            let left_h = head_h + 6.0 + 40.0;
            let many = store.items.len() >= 9;
            let pad = if many { 2.0 } else { 4.0 };
            let room = full - WHO - END;
            let cols = columns(store.items.len(), (room / 64.0) as usize);
            let cell = (room / cols as f32).floor();
            let style = if many { TypeStyle::new(12.0, 15.0, 400, 0.0) } else { TypeStyle::new(13.0, 16.0, 500, 0.0) };
            let shot = (cell - pad * 2.0).min(68.0);
            let names: Vec<Text> = store.items.iter().map(|i| self.name(ui, style, i, store.closed, cell - pad * 2.0)).collect();
            let tile = |name: &Text| 6.0 + shot + 3.0 + name.size().y + 6.0;
            let heights: Vec<f32> = names.chunks(cols).map(|row| row.iter().map(tile).fold(0.0, f32::max)).collect();
            let tiles_h = heights.iter().sum::<f32>();
            let (rect, _) = ui.allocate_exact_size(vec2(full, (tiles_h + 10.0).max(left_h + 20.0).round()), Sense::hover());
            fill(ui, rect);

            let y = (rect.center().y - left_h / 2.0).round();
            let who = self.who(ui, Rect::from_min_size(pos2(rect.left() + 6.0, y), vec2(WHO - 12.0, head_h)), store, false);
            let at = pos2(rect.left() + PAD, y + 4.0);
            paint_lines(ui, &head, at);
            self.copy_store(ui, &who, at, head[0].size(), store);
            let button = pos2(rect.left() + PAD, y + head_h + 6.0);
            self.open_button(ui, button, 0.0, store, bright);
            let end = button.x + open_store(bright).natural_width(ui) + 4.0 + CHEVRON / 2.0;
            let pressed = who.clicked() | self.chevron(ui, pos2(end, button.y + 20.0), store, false);

            let mut y = (rect.center().y - tiles_h / 2.0).round();
            for (row, h) in heights.iter().enumerate() {
                for (col, item) in store.items.iter().skip(row * cols).take(cols).enumerate() {
                    let name = &names[row * cols + col];
                    let r = Rect::from_min_size(pos2(rect.left() + WHO + cell * col as f32, y), vec2(cell, tile(name)));
                    let resp = self.product(ui, r, store, item, 18, true);
                    let photo = Rect::from_min_size(r.min + vec2(pad, 6.0), vec2(shot, shot));
                    self.shot(ui, photo, 14, store, item);
                    name.paint(ui.painter(), photo.left_bottom() + vec2(0.0, 3.0), s.on_surface);
                    self.copy_food(ui, photo, &resp, item);
                }
                y += h;
            }
            return pressed;
        }

        let small = full < SMALL;
        let button_w = if small { 0.0 } else { open_store(bright).natural_width(ui) + 4.0 };
        let who_w = full - PAD - button_w - CHEVRON - END - 4.0;
        let head = head(ui, who_w - 8.0);
        let head_h = (height(&head) + 8.0).max(40.0);
        let inner = full - PAD * 2.0;
        // As many photos in a row as fit at 32 px, none larger than 52.
        let cols = columns(store.items.len(), ((inner + 4.0) / 36.0) as usize);
        let shot = ((inner - 4.0 * (cols - 1) as f32) / cols as f32).floor().min(52.0);
        let shots_h = store.items.len().div_ceil(cols) as f32 * (shot + 4.0) - 4.0;
        let words = self.words(ui, store, inner);
        let h = 10.0 + head_h + 8.0 + shots_h + 6.0 + words.size().y + if small { 10.0 + 40.0 } else { 0.0 } + 12.0;
        let (rect, _) = ui.allocate_exact_size(vec2(full, h.round()), Sense::hover());
        fill(ui, rect);
        let mut y = rect.top() + 10.0;
        let who = self.who(ui, Rect::from_min_size(pos2(rect.left() + 6.0, y), vec2(PAD - 6.0 + who_w, head_h)), store, false);
        let at = pos2(rect.left() + PAD, y + (head_h - height(&head)) / 2.0);
        paint_lines(ui, &head, at);
        self.copy_store(ui, &who, at, head[0].size(), store);
        let middle = y + head_h / 2.0;
        if !small {
            self.open_button(ui, pos2(rect.right() - END - CHEVRON - button_w, middle - 20.0), 0.0, store, bright);
        }
        let pressed = who.clicked() | self.chevron(ui, pos2(rect.right() - END - CHEVRON / 2.0, middle), store, false);
        y += head_h + 8.0;
        for (i, item) in store.items.iter().enumerate() {
            let at = pos2(rect.left() + PAD + (shot + 4.0) * (i % cols) as f32, y + (shot + 4.0) * (i / cols) as f32);
            let r = Rect::from_min_size(at, vec2(shot, shot));
            self.shot(ui, r, 10, store, item);
            let resp = self.product(ui, r, store, item, 10, false);
            self.copy_food(ui, r, &resp, item);
        }
        y += shots_h + 6.0;
        words.paint(ui.painter(), pos2(rect.left() + PAD, y), s.on_surface_variant);
        if small {
            self.open_button(ui, pos2(rect.left() + PAD, y + words.size().y + 10.0), inner, store, bright);
        }
        pressed
    }

    /// A store in one row: its products in columns that line up from row to row, or on a narrow
    /// window its photo and their names.
    fn line(&self, ui: &mut Ui, store: &Store) -> bool {
        let (s, full) = (self.s, ui.available_width());
        let color = if store.closed { s.on_surface_variant } else { s.on_surface };
        if full >= WIDE {
            const COLS: usize = 4;
            let title = Titled::new(ui, &s, NAME, &store.name, color, fresh(store), WHO - PAD - 8.0);
            let facts = clamp(ui, FACTS, &facts(store), "", s.on_surface_variant, WHO - PAD - 8.0, 2);
            let who_h = title.height() + tall(&facts);
            let cell = ((full - WHO - CHEVRON - END) / COLS as f32).floor();
            let names: Vec<Text> = store.items.iter().map(|i| self.name(ui, FOOD, i, store.closed, food_width(cell))).collect();
            let heights: Vec<f32> = names.chunks(COLS).map(|row| row.iter().map(|n| food_height(std::slice::from_ref(n))).fold(0.0, f32::max)).collect();
            let foods_h = heights.iter().sum::<f32>();
            let (rect, _) = ui.allocate_exact_size(vec2(full, 50.0_f32.max(who_h + 8.0).max(foods_h).round()), Sense::hover());
            let who = self.who(ui, Rect::from_min_size(rect.min + vec2(6.0, 2.0), vec2(WHO - 12.0, rect.height() - 4.0)), store, false);
            let at = pos2(rect.left() + PAD, (rect.center().y - who_h / 2.0).round());
            title.paint(ui, &s, at);
            facts.paint(ui.painter(), at + vec2(0.0, title.height()), s.on_surface_variant);
            self.copy_store(ui, &who, at, title.line(), store);
            let mut y = (rect.center().y - foods_h / 2.0).round();
            for (row, h) in heights.iter().enumerate() {
                for (col, item) in store.items.iter().skip(row * COLS).take(COLS).enumerate() {
                    let r = Rect::from_min_size(pos2(rect.left() + WHO + cell * col as f32, y), vec2(cell, *h));
                    self.food(ui, r, store, item, std::slice::from_ref(&names[row * COLS + col]));
                }
                y += h;
            }
            return who.clicked() | self.chevron(ui, pos2(rect.right() - END - CHEVRON / 2.0, rect.center().y), store, false);
        }

        const PIC: f32 = 44.0;
        let x = 12.0 + PIC + 12.0;
        let width = full - x - 4.0 - CHEVRON - END;
        let time = text(ui, FACTS, time(store), s.on_surface_variant, f32::INFINITY);
        let time_w = if time.size().x > 0.0 { time.size().x + 12.0 } else { 0.0 };
        let title = Titled::new(ui, &s, NAME, &store.name, color, fresh(store), width - time_w);
        let words = self.words(ui, store, width);
        let text_h = title.height() + words.size().y;
        let (rect, _) = ui.allocate_exact_size(vec2(full, (text_h.max(PIC) + 16.0).max(64.0).round()), Sense::hover());
        let who = self.who(ui, Rect::from_min_max(rect.min + vec2(4.0, 3.0), pos2(rect.left() + x + width + 4.0, rect.bottom() - 3.0)), store, false);
        photo(ui, Rect::from_min_size(pos2(rect.left() + 12.0, rect.center().y - PIC / 2.0), vec2(PIC, PIC)), 12, &store.image, store.closed);
        let at = pos2(rect.left() + x, (rect.center().y - text_h / 2.0).round());
        title.paint(ui, &s, at);
        time.paint(ui.painter(), at + vec2(width - time.size().x, 1.0), s.on_surface_variant);
        words.paint(ui.painter(), at + vec2(0.0, title.height()), s.on_surface_variant);
        // Not over the time, which stands where a long name ends.
        self.copy_store(ui, &who, at, title.line().min(vec2(width - time_w - 20.0, f32::INFINITY)), store);
        who.clicked() | self.chevron(ui, pos2(rect.right() - END - CHEVRON / 2.0, rect.center().y), store, false)
    }

    /// The store open in place: its photo, "Open store", then a row for each product.
    fn opened(&self, ui: &mut Ui, store: &Store, radius: CornerRadius) -> bool {
        const PIC: f32 = 48.0;
        /// Narrower, the button leaves the name too little room and goes under it.
        const BESIDE: f32 = 520.0;
        let (s, full) = (self.s, ui.available_width());
        let back = ui.painter().add(Shape::Noop);
        let small = full < BESIDE;
        let button_w = if small { 0.0 } else { open_store(true).natural_width(ui) + 8.0 };
        let x = PAD + PIC + PAD;
        let width = full - x - PAD - button_w - CHEVRON - END;
        let title = Titled::new(ui, &s, TITLE, &store.name, s.on_surface, fresh(store), width);
        let km = tr!("meals_km_away", km = widgets::dec(store.km, 1));
        let facts = clamp(ui, FACTS, &dots([&time(store), &km, &store.kind]), "", s.on_surface_variant, width, 2);
        let text_h = title.height() + facts.size().y;
        let head_h = text_h.max(PIC) + 24.0;
        let (rect, _) = ui.allocate_exact_size(vec2(full, (head_h + if small { 40.0 + 12.0 } else { 0.0 }).round()), Sense::hover());
        let middle = rect.top() + head_h / 2.0;
        let who = self.who(ui, Rect::from_min_max(rect.min + vec2(8.0, 4.0), pos2(rect.left() + x + width + 6.0, rect.top() + head_h - 4.0)), store, true);
        photo(ui, Rect::from_min_size(pos2(rect.left() + PAD, middle - PIC / 2.0), vec2(PIC, PIC)), 12, &store.image, store.closed);
        let at = pos2(rect.left() + x, (middle - text_h / 2.0).round());
        title.paint(ui, &s, at);
        facts.paint(ui.painter(), at + vec2(0.0, title.height()), s.on_surface_variant);
        self.copy_store(ui, &who, at, title.line(), store);
        if small {
            self.open_button(ui, pos2(rect.left() + PAD, rect.top() + head_h), full - PAD * 2.0, store, true);
        } else {
            self.open_button(ui, pos2(rect.right() - END - CHEVRON - button_w, middle - 20.0), 0.0, store, true);
        }
        let pressed = who.clicked() | self.chevron(ui, pos2(rect.right() - END - CHEVRON / 2.0, middle), store, true);
        for (i, item) in store.items.iter().enumerate() {
            divider(ui);
            let last = if i + 1 == store.items.len() { CornerRadius { nw: 0, ne: 0, ..radius } } else { CornerRadius::ZERO };
            self.product_row(ui, store, item, last);
        }
        let all = Rect::from_min_max(rect.min, pos2(rect.right(), ui.cursor().top()));
        ui.painter().set(back, Shape::rect_filled(all, radius, s.surface_container_high));
        pressed
    }

    /// A product of the open store: its photo, the food with its tag, why it is there, its group,
    /// the store's name for it and the price, how many to buy and ⋯. The row opens it on the service.
    fn product_row(&self, ui: &mut Ui, store: &Store, item: &Item, radius: CornerRadius) {
        const EDGE: f32 = 20.0;
        const MORE: f32 = 32.0;
        let s = self.s;
        let (have, pinned) = (self.home(item), has(&self.st.pins, &item.name));
        let tag = if have {
            Some(tr("meals_at_home"))
        } else if pinned {
            Some(tr("meals_every_list"))
        } else {
            item.season.then(|| tr("meals_in_season"))
        };
        let full = ui.available_width();
        let amount = text(ui, TypeStyle::new(14.0, 20.0, 500, 0.0), times(item).trim_start(), s.on_surface, f32::INFINITY);
        let amount_w = if item.amount > 1 { amount.size().x + PAD } else { 0.0 };
        let x = EDGE + SHOT + PAD;
        let width = (full - x - amount_w - 8.0 - MORE - EDGE).max(40.0);
        let color = if have { s.on_surface_variant } else { s.on_surface };
        let title = Titled::new(ui, &s, TypeStyle::new(16.0, 24.0, 600, 0.0), &item.name, color, tag, width);
        let why = clamp(ui, D_STYLE, self.list.why(item), "", color, width, usize::MAX);
        let line = clamp(ui, D_STYLE, &sold_as(item), &format!(" · {}", price(item)), s.on_surface_variant, width, 3);
        let text_h = title.height() + tall(&why) + line.size().y;
        let (rect, _) = ui.allocate_exact_size(vec2(full, text_h.max(SHOT) + 12.0), Sense::hover());
        let resp = self.press(ui, rect, food_id(store, item), radius, &label(item));
        let photo = Rect::from_min_size(pos2(rect.left() + EDGE, rect.center().y - SHOT / 2.0), vec2(SHOT, SHOT));
        self.shot(ui, photo, 10, store, item);
        self.copy_food(ui, photo, &resp, item);
        let at = pos2(rect.left() + x, (rect.center().y - text_h / 2.0).round());
        title.paint(ui, &s, at);
        why.paint(ui.painter(), at + vec2(0.0, title.height()), color);
        line.paint(ui.painter(), at + vec2(0.0, title.height() + tall(&why)), s.on_surface_variant);
        let more = Rect::from_center_size(pos2(rect.right() - EDGE - MORE / 2.0, rect.center().y), vec2(MORE, MORE));
        amount.paint(ui.painter(), pos2(more.left() - 8.0 - amount.size().x, rect.center().y - 10.0), s.on_surface);
        let tip = format!("{}: {}", tr("today_more"), item.name);
        let dots = round_icon(ui, more, resp.id.with("more"), Icon::MoreHoriz, 20.0, Sense::click(), &tip);
        if resp.clicked() {
            open(ui, self.c, &item.pack.url);
        }
        product_menu(self.c, item, (have, pinned), &dots);
    }

    /// A small photo and lines of text beside it; the first is the product's name.
    fn food(&self, ui: &mut Ui, rect: Rect, store: &Store, item: &Item, lines: &[Text]) {
        let resp = self.product(ui, rect, store, item, 14, true);
        let pic = Rect::from_min_size(pos2(rect.left() + FOOD_PAD, rect.center().y - SHOT / 2.0), vec2(SHOT, SHOT));
        self.shot(ui, pic, 10, store, item);
        self.copy_food(ui, pic, &resp, item);
        paint_lines(ui, lines, pos2(pic.right() + FOOD_GAP, (rect.center().y - height(lines) / 2.0).round()));
    }

    /// Where a press opens the product on the service. Its hint says why it is on the list, and
    /// what it is where the product isn't `named` beside its photo.
    fn product(&self, ui: &Ui, rect: Rect, store: &Store, item: &Item, radius: u8, named: bool) -> Response {
        let resp = self.press(ui, rect, food_id(store, item), CornerRadius::same(radius), &label(item));
        // On the copy button, which lies over it, the hint is the button's.
        if resp.hovered() || !resp.contains_pointer() {
            let name = if named { String::new() } else { label(item) };
            let lines = [&name, self.list.why(item), &format!("{} · {}", sold_as(item), price(item))];
            tip(&resp, &lines.into_iter().filter(|line| !line.is_empty()).collect::<Vec<_>>().join("\n"));
        }
        if resp.clicked() {
            open(ui, self.c, &item.pack.url);
        }
        resp
    }

    /// A product's photo: a leaf on what is in season, fainter at home or in a closed store.
    fn shot(&self, ui: &mut Ui, rect: Rect, radius: u8, store: &Store, item: &Item) {
        let faint = store.closed || self.home(item);
        photo(ui, rect, radius, &item.pack.image, faint);
        if item.season {
            let at = rect.max - vec2(10.0, 10.0);
            ui.painter().circle_filled(at, 8.0, self.s.surface_container_low);
            Icon::Eco.widget(false, self.s.primary, 12.0).paint_at(ui, Rect::from_center_size(at, vec2(12.0, 12.0)));
        }
    }

    /// "Tofu ×2, Edamame, Kimchi": the products of a store on a narrow window.
    fn words(&self, ui: &Ui, store: &Store, width: f32) -> Text {
        let names: Vec<String> = store.items.iter().map(label).collect();
        clamp(ui, FACTS, &names.join(", "), "", self.s.on_surface_variant, width, usize::MAX)
    }
}

/// A name with a tag after it, or under it where the line has no room for both.
struct Titled {
    name: Text,
    tag: Option<(Text, bool)>,
}

impl Titled {
    fn new(ui: &Ui, s: &ColorScheme, style: TypeStyle, name: &str, color: Color32, tag: Option<&str>, width: f32) -> Self {
        let name = clamp(ui, style, name, "", color, width, 2);
        let tag = tag.map(|t| {
            let t = text(ui, TAG, t, s.on_surface_variant, f32::INFINITY);
            let under = name.size().x + 8.0 + t.size().x + 12.0 > width;
            (t, under)
        });
        Self { name, tag }
    }

    fn height(&self) -> f32 {
        self.name.size().y + if matches!(self.tag, Some((_, true))) { 24.0 } else { 0.0 }
    }

    /// The name with the tag that stands after it.
    fn line(&self) -> Vec2 {
        let tag = self.tag.iter().filter(|(_, under)| !under).map(|(t, _)| 8.0 + t.size().x + 12.0).sum::<f32>();
        self.name.size() + vec2(tag, 0.0)
    }

    fn paint(&self, ui: &Ui, s: &ColorScheme, at: Pos2) {
        self.name.paint(ui.painter(), at, s.on_surface);
        if let Some((t, under)) = &self.tag {
            let size = self.name.size();
            let at = at + if *under { vec2(0.0, size.y + 2.0) } else { vec2(size.x + 8.0, (self.name.line() - 20.0) / 2.0) };
            let rect = Rect::from_min_size(at, vec2(t.size().x + 12.0, 20.0));
            ui.painter().rect_stroke(rect, CornerRadius::same(6), Stroke::new(1.0, s.outline), StrokeKind::Inside);
            t.paint(ui.painter(), rect.min + vec2(6.0, 2.0), s.on_surface_variant);
        }
    }
}

/// "**Special shops** · for a change, soonest first" over a surface.
fn heading(ui: &mut Ui, s: &ColorScheme, title: &str, why: &str) {
    let mut job = LayoutJob::default();
    job.append(title, 0.0, NAME.text_format(s.primary));
    job.append(&format!(" · {why}"), 0.0, D_STYLE.text_format(s.on_surface_variant));
    job.wrap.max_width = ui.available_width() - PAD * 2.0;
    let t = lay(ui, job, D_STYLE);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 9.0 + t.size().y + 5.0), Sense::hover());
    t.paint(ui.painter(), rect.min + vec2(PAD, 9.0), s.on_surface_variant);
}

fn surface(ui: &mut Ui, fill: Color32, add: impl FnOnce(&mut Ui)) {
    egui::Frame::new().fill(fill).corner_radius(CornerRadius::same(RADIUS)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui);
    });
}

/// "Skipped, already at home: …", the last line.
fn skipped(ui: &mut Ui, st: &MealsView) {
    if !st.lines.skipped.is_empty() {
        ui.add_space(14.0);
        egui::Frame::new().inner_margin(egui::Margin::symmetric(PAD as i8, 0)).show(ui, |ui| {
            para(ui, &st.lines.skipped, D_STYLE, Theme::get(ui.ctx()).scheme.on_surface_variant);
        });
        ui.add_space(16.0);
    }
}

fn corners(first: bool, last: bool) -> CornerRadius {
    let (top, bottom) = (if first { RADIUS } else { 0 }, if last { RADIUS } else { 0 });
    CornerRadius { nw: top, ne: top, sw: bottom, se: bottom }
}

fn store_id(slug: &str) -> Id {
    Id::new(("cm-meals-store", slug))
}

fn food_id(store: &Store, item: &Item) -> Id {
    store_id(&store.slug).with(&item.name)
}

fn open_store(bright: bool) -> Button {
    Button::new(tr("meals_open_store")).icon(Icon::Open).style(if bright { Style::Filled } else { Style::Tonal }).size(Size::S)
}

/// A round icon button.
fn round_icon(ui: &Ui, rect: Rect, id: Id, icon: Icon, size: f32, sense: Sense, tip: &str) -> Response {
    let s = Theme::get(ui.ctx()).scheme;
    let resp = ui.interact(rect, id, sense).on_hover_cursor(egui::CursorIcon::PointingHand);
    let radius = rect.width() / 2.0;
    state_layer(ui, &resp, rect, CornerRadius::same(radius as u8), s.on_surface_variant);
    if resp.has_focus() {
        paint::focus_ring(ui.painter(), rect.shrink(3.0), Radii::all(radius), s.secondary);
    }
    icon.widget(false, s.on_surface_variant, size).paint_at(ui, Rect::from_center_size(rect.center(), vec2(size, size)));
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, tip));
    tooltip(resp, tip, None)
}

/// The button that copies a name: there while the pointer is `over` what it belongs to, or on the
/// button itself, which lies on top of that. The ⋯ menu of a product has the same for the keyboard.
fn copy_button(ui: &Ui, rect: Rect, over: &Response) -> bool {
    let id = over.id.with("copy");
    if !over.hovered() && !ui.ctx().read_response(id).is_some_and(|button| button.hovered()) {
        return false;
    }
    ui.painter().circle_filled(rect.center(), rect.width() / 2.0, Theme::get(ui.ctx()).scheme.secondary_container);
    round_icon(ui, rect, id, Icon::Copy, (rect.width() * 0.64).round(), Sense::CLICK, tr("meals_copy_name")).clicked()
}

/// The place of that button on a photo: clear of its middle, where a press opens the product.
/// It is a little inside: egui gives the pointer beside the corner to what is nearest, and with the
/// button as near as the photo each of them would take it in turn, and the button would blink.
fn corner(photo: Rect) -> Rect {
    let size = COPY.min(photo.width() / 2.0 - 3.0);
    Rect::from_min_size(photo.right_top() + vec2(-size - 2.0, 2.0), Vec2::splat(size))
}

fn copy(ctx: &Context, c: &Ctx<'_>, name: &str) {
    ctx.copy_text(name.to_owned());
    c.say(tr!("meals_copied", name = name));
}

/// A photo; a quiet square until it is there, or when there is none.
fn photo(ui: &mut Ui, rect: Rect, radius: u8, url: &str, faint: bool) {
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect));
    if faint {
        child.multiply_opacity(0.45);
    }
    if !crate::photos::show(&mut child, url, rect.size(), radius) {
        child.painter().rect_filled(rect, CornerRadius::same(radius), Theme::get(ui.ctx()).scheme.surface_container_highest);
    }
}

/// A line without a text (no time, no kind) takes no room.
fn tall(t: &Text) -> f32 {
    if t.galley.text().is_empty() { 0.0 } else { t.size().y }
}

fn height(lines: &[Text]) -> f32 {
    lines.iter().map(tall).sum()
}

/// How many of `n` things stand in a row that has room for `max`: all, or as many as in the others.
fn columns(n: usize, max: usize) -> usize {
    let n = n.max(1);
    n.div_ceil(n.div_ceil(max.max(1)))
}

fn paint_lines(ui: &Ui, lines: &[Text], mut at: Pos2) {
    for t in lines {
        t.paint(ui.painter(), at, Color32::PLACEHOLDER);
        at.y += tall(t);
    }
}

fn food_width(cell: f32) -> f32 {
    cell - FOOD_PAD * 2.0 - SHOT - FOOD_GAP
}

fn food_height(lines: &[Text]) -> f32 {
    height(lines).max(SHOT) + 8.0
}

/// `t` in at most `rows` lines with "…" where it had to be cut, and `tail` ("×3", a price) always
/// after it. It breaks at spaces and hyphens only; a word longer than the line is cut on its own.
fn clamp(ui: &Ui, style: TypeStyle, t: &str, tail: &str, color: Color32, width: f32, rows: usize) -> Text {
    let faint = Theme::get(ui.ctx()).scheme.on_surface_variant;
    let fits = |line: &str| text(ui, style, line, color, f32::INFINITY).size().x <= width;
    let head: String = t.split_inclusive([' ', '-']).map(|w| if fits(w.trim_end()) { w.to_owned() } else { cut(w, fits) + " " }).collect();
    let head = head.trim_end();
    let mut lines = wrap(&format!("{head}{tail}"), fits);
    if lines.split('\n').count() > rows {
        let short = cut(head, |h| {
            let lines = wrap(&format!("{h}{tail}"), fits);
            lines.split('\n').count() <= rows && lines.split('\n').all(fits)
        });
        lines = wrap(&format!("{short}{tail}"), fits);
    }
    // A break takes the place of a space: the tail is as long as it was.
    let (head, tail) = lines.split_at(lines.len() - tail.len());
    let mut job = LayoutJob::default();
    job.append(head, 0.0, style.text_format(color));
    job.append(tail, 0.0, style.with_weight(400).text_format(faint));
    lay(ui, job, style)
}

/// `t` with a line break wherever the next word no longer `fits`. (egui's own wrapping starts a
/// line with the space that had no room, and breaks words.)
fn wrap(t: &str, fits: impl Fn(&str) -> bool) -> String {
    let (mut out, mut line) = (String::new(), 0);
    for word in t.split_inclusive([' ', '-']) {
        if out.len() > line && !fits(&format!("{}{}", &out[line..], word.trim_end())) {
            if out.ends_with(' ') {
                out.pop();
            }
            out.push('\n');
            line = out.len();
        }
        out += word;
    }
    out
}

/// The longest start of `t` that `fits` with "…" after it.
fn cut(t: &str, fits: impl Fn(&str) -> bool) -> String {
    // (A long word cut before may already end with dots.)
    t.char_indices().rev().map(|(i, _)| format!("{}…", t[..i].trim_end_matches([' ', '…']))).find(|s| fits(s)).unwrap_or("…".into())
}

/// What there is of `parts` with " · " between.
fn dots<const N: usize>(parts: [&str; N]) -> String {
    parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · ")
}

/// "20–30 min", "Closed now", or nothing when the service didn't say.
fn time(store: &Store) -> String {
    if store.closed {
        tr("meals_closed_now").to_owned()
    } else if store.eta.is_empty() {
        String::new()
    } else {
        tr!("meals_eta_min", eta = store.eta.replace('-', "–"))
    }
}

fn facts(store: &Store) -> String {
    dots([&time(store), &store.kind])
}

fn fresh(store: &Store) -> Option<&'static str> {
    store.to_try.then(|| tr("meals_to_try"))
}

/// Closed ones last, then by the minutes of "20-30"; one without a time after those with.
fn soonest(store: &Store) -> (bool, Vec<u32>) {
    let minutes: Vec<u32> = store.eta.split('-').filter_map(|m| m.trim().parse().ok()).collect();
    (store.closed, if minutes.is_empty() { vec![u32::MAX] } else { minutes })
}

/// " ×3", nothing for one.
fn times(item: &Item) -> String {
    if item.amount > 1 { format!(" ×{}", item.amount) } else { String::new() }
}

fn label(item: &Item) -> String {
    item.name.clone() + &times(item)
}

/// The store's name for a product, after the food's group.
fn sold_as(item: &Item) -> String {
    dots([if item.group == item.name { "" } else { &item.group }, &item.pack.title])
}

fn price(item: &Item) -> String {
    let price = money(item.pack.price, &item.pack.currency);
    if item.pack.by_weight { tr!("meals_per_kg", price = price) } else { price }
}

/// The ⋯ menu of a product: what the next lists do with this food, and its name to copy.
fn product_menu(c: &Ctx<'_>, item: &Item, (have, pinned): (bool, bool), dots: &Response) {
    let another = MenuItem::new(tr("meals_find_another_in_this_store")).icon(Icon::Search);
    let another = if item.others.is_empty() { another.sub(tr("meals_nothing_like_it_here")).enabled(false) } else { another };
    let picked = Menu::new(("cm-meals-more", dots.id))
        .item(MenuItem::new(tr("meals_i_have_it")).sub(tr("meals_skip_it_on_the_next_list")).icon(Icon::Home).selected(have))
        .item(MenuItem::new(tr("meals_on_every_list")).sub(tr("meals_keep_it_from_list_to")).icon(Icon::PushPin).selected(pinned))
        .item(MenuItem::new(tr("meals_not_for_me")).sub(tr("meals_never_offer_it_again")).icon(Icon::Block))
        .item(another)
        .divider()
        .item(MenuItem::new(tr("meals_copy_name")).icon(Icon::Copy))
        .align_right(true)
        .attach(dots);
    let food = item.name.clone();
    match picked {
        Some(0) => c.run(move |s| meals::meals_mark(s, &food, Mark::Have, !have)),
        Some(1) => c.run(move |s| meals::meals_mark(s, &food, Mark::Pin, !pinned)),
        Some(2) => {
            let back = food.clone();
            let undo = move |s: &Arc<Shared>| {
                meals::meals_mark(s, &back, Mark::Never, false)?;
                // "Not for me" ended the other marks: they come back with it.
                for (mark, on) in [(Mark::Have, have), (Mark::Pin, pinned)] {
                    if on {
                        meals::meals_mark(s, &back, mark, true)?;
                    }
                }
                Ok(tr!("meals_is_back_on_the_list", name = back))
            };
            let never = move |s: &Arc<Shared>| meals::meals_mark(s, &food, Mark::Never, true).map(|()| tr!("meals_wont_be_offered_again", name = food));
            c.run_undoable(never, 10.0, Undo { label: tr("blocking_undo"), run: Box::new(undo) });
        }
        Some(3) => c.run_say(move |s| meals::meals_another(s, &food).map(|title| tr!("meals_swapped_for", title = title))),
        Some(_) => copy(&dots.ctx, c, &food),
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use egui::{Event, Modifiers, RawInput};

    use super::*;

    /// Two products side by side: the button is on the one under the pointer and never on both, a
    /// press on it copies and opens nothing, and it stays while the pointer is on it or beside it.
    #[test]
    fn the_copy_button_takes_its_own_presses() {
        let ctx = Context::default();
        let mut fonts = egui::FontDefinitions::default();
        nikgob_md3e::typography::install_fonts(&mut fonts);
        ctx.set_fonts(fonts);
        nikgob_md3e::icons::install(&ctx);
        Theme::default().install(&ctx);
        let tiles = [0.0, SHOT + 4.0].map(|x| Rect::from_min_size(pos2(x, 0.0), Vec2::splat(SHOT)));
        let mut time = 0.0;
        // What a frame gave: the tiles with the button, the ones it copied and the ones that opened.
        let mut frame = |events: Vec<Event>| {
            time += 0.05;
            let input = RawInput { time: Some(time), screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(300.0, 200.0))), events, ..Default::default() };
            let mut got = [vec![], vec![], vec![]];
            let mut out = ctx.run_ui(input, |ui| {
                // The list is scrolled a little: its edge cuts the photos off.
                ui.set_clip_rect(Rect::everything_below(6.0));
                got = [vec![], vec![], vec![]];
                for (i, tile) in tiles.into_iter().enumerate() {
                    let over = ui.interact(tile, Id::new(("tile", i)), Sense::click());
                    if copy_button(ui, corner(tile), &over) {
                        got[1].push(i);
                    }
                    if ui.ctx().viewport(|v| v.this_pass.widgets.contains(over.id.with("copy"))) {
                        got[0].push(i);
                    }
                    if over.clicked() {
                        got[2].push(i);
                    }
                }
            });
            out.textures_delta.clear();
            got
        };
        let mut click = |at: Pos2| {
            let press = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            frame(vec![Event::PointerMoved(at)]);
            let there = frame(vec![])[0].clone();
            assert_eq!(frame(vec![press(true)])[0], there, "it stays while pressed");
            let [_, copied, opened] = frame(vec![press(false)]);
            (there, copied, opened)
        };
        assert_eq!(click(tiles[0].center()), (vec![0], vec![], vec![0]));
        assert_eq!(click(corner(tiles[0]).center()), (vec![0], vec![0], vec![]));
        assert_eq!(click(corner(tiles[1]).center()), (vec![1], vec![1], vec![]));
        assert_eq!(click(tiles[1].right_top() + vec2(2.0, 8.0)), (vec![1], vec![], vec![1]), "beside the corner");
        assert_eq!(click(pos2(SHOT + 2.0, 30.0)).0.len(), 1, "between the two");
        assert_eq!(click(pos2(corner(tiles[1]).center().x, 3.0)).0, [1], "over the edge of the list");
        assert_eq!(click(pos2(250.0, 150.0)), (vec![], vec![], vec![]));
    }

    #[test]
    fn long_names_end_with_dots() {
        assert_eq!(cut("Sun-dried tomatoes", |t| t.chars().count() <= 11), "Sun-dried…");
        assert_eq!(cut("Хлеб цельнозер… ржаной", |t| t.chars().count() <= 17), "Хлеб цельнозер…");
        assert_eq!(cut("Tofu", |_| false), "…");
        assert_eq!(wrap("Sun-dried tomatoes ×2", |t| t.chars().count() <= 9), "Sun-dried\ntomatoes\n×2");
        assert_eq!(wrap("Sun-dried tomatoes ×2", |t| t.chars().count() <= 8), "Sun-\ndried\ntomatoes\n×2");
    }

    #[test]
    fn tiles_fill_their_rows() {
        assert_eq!([(8, 10), (10, 10), (12, 10), (21, 10), (0, 10)].map(|(n, max)| columns(n, max)), [8, 10, 6, 7, 1]);
    }

    #[test]
    fn nothing_known_leaves_no_stray_dot() {
        let mut store = Store { eta: "20-30".into(), kind: "Deli".into(), ..Default::default() };
        assert!(facts(&store).starts_with("20–30") && facts(&store).ends_with(" · Deli"));
        store.eta.clear();
        assert_eq!(facts(&store), "Deli");
        store.kind.clear();
        assert_eq!(facts(&store), "");
    }

    #[test]
    fn soonest_first_closed_last() {
        let store = |eta: &str, closed: bool| Store { eta: eta.into(), closed, ..Default::default() };
        let mut stores = [store("5-15", true), store("", false), store("20-35", false), store("20-30", false)];
        stores.sort_by_key(soonest);
        assert_eq!(stores.map(|s| s.eta), ["20-30", "20-35", "", "5-15"]);
    }
}
