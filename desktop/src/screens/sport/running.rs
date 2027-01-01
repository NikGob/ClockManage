//! Sport's "Running": the coach with its face and its words, and the races one can still enter, as
//! cards with a picture, the day, the place and the distances. While the coach is off the tab says
//! what it would do and turns it on.

use std::sync::{Arc, Mutex};

use clockmanage_backend::coach::{self as backend, By, CoachView};
use clockmanage_core::chrono::{Datelike, NaiveDate};
use clockmanage_core::clock::{self, Ts, TzSpec};
use clockmanage_core::coach::{Job, Mood, Word};
use clockmanage_core::i18n::tr;
use clockmanage_core::races::Race;
use clockmanage_core::tr;
use egui::text::TextWrapping;
use egui::{pos2, vec2, Align, Color32, CornerRadius, Id, Layout, Margin, Pos2, Rect, Sense, Shape, Stroke, Ui, UiBuilder, Vec2, WidgetInfo, WidgetType};
use nikgob_md3e::components::{LoadingIndicator, Style};
use nikgob_md3e::{with_opacity, ColorScheme, Icon, Theme, TypeRole, TypeStyle};

use super::face::{self, Look};
use super::setup;
use crate::app::{Ctx, Loader};
use crate::photos;
use crate::screens::log::seg::{lay, state_layer, text, Text};
use crate::screens::log::{date_label, month_short};
use crate::screens::settings::ai;
use crate::screens::settings::{badge_row, btn, item, section, Badge};
use crate::screens::today::btn::click_interact;
use crate::screens::today::{GAP, WIDE};
use crate::widgets;

/// A card is at least this wide, its picture 8:5 as the drawn ones are.
const CARD: f32 = 270.0;
const PICTURE: f32 = 400.0 / 640.0;
const RADIUS: f32 = 28.0;
/// The picture's distance from the card's edge.
const EDGE: f32 = 8.0;

/// In place of a race's picture that there is none of.
const DRAWN: [(&str, &[u8]); 4] = [
    ("bytes://cm-race-1.svg", include_bytes!("../../../../pwa/race-1.svg")),
    ("bytes://cm-race-2.svg", include_bytes!("../../../../pwa/race-2.svg")),
    ("bytes://cm-race-3.svg", include_bytes!("../../../../pwa/race-3.svg")),
    ("bytes://cm-race-4.svg", include_bytes!("../../../../pwa/race-4.svg")),
];

#[derive(Default)]
pub struct Running {
    loader: Loader<CoachView>,
    seen: Option<CoachView>,
    /// The race whose pages are being read before it opens.
    opening: Arc<Mutex<Option<String>>>,
    /// When the backend was last told that the races are on the screen.
    told: f64,
    /// The agent's own words about a failure are unfolded.
    details: bool,
}

/// "1–2 May 2027".
fn days(race: &Race) -> String {
    let end = race.last_day.unwrap_or(race.date);
    let day = |d: NaiveDate| format!("{} {}", d.day(), month_short(d.month()));
    let from = match race.date {
        d if d == end => String::new(),
        d if d.month() == end.month() => format!("{}–", d.day()),
        d => format!("{} – ", day(d)),
    };
    format!("{from}{} {}", day(end), end.year())
}

/// "12:40", with the day when it wasn't today.
fn moment(at: Ts, now: Ts, tz: TzSpec) -> String {
    let day = clock::local_date(at, tz);
    let time = clock::hm(at, tz);
    if day == clock::local_date(now, tz) { time } else { format!("{} {}, {time}", day.day(), month_short(day.month())) }
}

/// At most `rows` lines of `t`.
fn lines(ui: &Ui, style: TypeStyle, t: &str, color: Color32, width: f32, rows: usize) -> Text {
    let mut job = egui::text::LayoutJob::single_section(t.to_owned(), style.text_format(color));
    job.wrap = TextWrapping { max_width: width, max_rows: rows, ..TextWrapping::default() };
    lay(ui, job, style)
}

/// What the face shows.
fn look(seen: Option<&CoachView>) -> Look {
    match seen {
        Some(CoachView { at_work: Some(_), .. }) => Look::Thinking,
        Some(CoachView { word: Some(word), .. }) => Look::Mood(word.mood),
        _ => Look::Mood(Mood::Happy),
    }
}

/// The face in a square of its own.
fn face_of(ui: &mut Ui, id: &str, side: f32, look: Look) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
    face::paint(ui, Id::new(("cm-coach-face", id)), rect, look);
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Image, true, tr("coach_ai_coach")));
}

/// What the coach says, in a bubble whose tail points at its face: on the left, or above.
fn bubble(ui: &mut Ui, face: Pos2, above: bool, add: impl FnOnce(&mut Ui)) {
    let s = Theme::get(ui.ctx()).scheme;
    let tail = ui.painter().add(Shape::Noop);
    let frame = egui::Frame::new().fill(s.surface_container).corner_radius(RADIUS).inner_margin(Margin::symmetric(24, 20));
    let rect = frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;
        add(ui);
    });
    let rect = rect.response.rect;
    let points = if above {
        let x = face.x.clamp(rect.left() + RADIUS, rect.right() - RADIUS);
        vec![pos2(x - 12.0, rect.top() + 1.0), pos2(x, rect.top() - 14.0), pos2(x + 12.0, rect.top() + 1.0)]
    } else {
        let y = face.y.clamp(rect.top() + RADIUS, rect.bottom() - RADIUS);
        vec![pos2(rect.left() + 1.0, y - 12.0), pos2(rect.left() + 1.0, y + 12.0), pos2(rect.left() - 14.0, y)]
    };
    ui.painter().set(tail, Shape::convex_polygon(points, s.surface_container, Stroke::NONE));
}

/// The headline of the bubble and the words under it.
fn says(ui: &mut Ui, s: &ColorScheme, headline: &str, words: &str) {
    ui.add(egui::Label::new(TypeRole::TitleLarge.emphasized().rich(headline, s.on_surface)).wrap());
    ui.add_space(6.0);
    widgets::text(ui, TypeRole::BodyLarge, words, s.on_surface);
}

impl Running {
    pub fn entered(&mut self) {
        self.loader.reload();
    }

    fn load(&mut self, c: &Ctx<'_>) {
        if let Some(Ok(v)) = self.loader.get(c, |s| Ok(backend::coach_state(s))).and_then(|mut g| g.take()) {
            self.seen = Some(v);
        }
    }

    /// The small card on Today; true: to the tab.
    pub fn brief(&mut self, ui: &mut Ui, c: &Ctx<'_>) -> bool {
        self.load(c);
        let Some(seen) = &self.seen else { return false };
        let s = Theme::get(ui.ctx()).scheme;
        let (title, next) = match (&seen.at_work, &seen.word) {
            (Some(Job::Word), _) => (tr("coach_im_looking_at_your_training"), ""),
            (Some(Job::Races), _) => (tr("coach_im_looking_for_races"), ""),
            (None, Some(word)) => (word.headline.as_str(), word.next.as_str()),
            (None, None) => (tr("coach_hi_im_your_coach"), tr("coach_ask_me_how_it_goes")),
        };
        let races = tr!("coach_races_with_places_left", n = seen.races.len());
        let mut go = false;
        section(ui, None, None, |ui| {
            let top = ui.cursor().min;
            let back = ui.painter().add(Shape::Noop);
            let frame = egui::Frame::new().inner_margin(16).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 16.0;
                    face_of(ui, "brief", 72.0, look(Some(seen)));
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.add(egui::Label::new(TypeRole::TitleMedium.emphasized().rich(title, s.on_surface)).wrap());
                        if !next.is_empty() {
                            widgets::muted(ui, next);
                        }
                        ui.label(TypeRole::LabelLarge.emphasized().rich(&races, s.primary));
                    });
                });
            });
            let rect = Rect::from_min_max(top, frame.response.rect.max);
            let resp = click_interact(ui, rect, Id::new("cm-coach-brief"));
            resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, format!("{}: {title}. {next} {races}", tr("coach_ai_coach"))));
            state_layer(ui, &resp, rect, CornerRadius::same(RADIUS as u8), s.on_surface);
            if resp.has_focus() {
                ui.painter().set(back, Shape::rect_stroke(rect, RADIUS, Stroke::new(3.0, s.secondary), egui::StrokeKind::Outside));
            }
            go = resp.clicked();
        });
        go
    }

    pub fn show(&mut self, ui: &mut Ui, c: &mut Ctx<'_>) {
        // As wide as the scroll bar leaves.
        let w = ui.available_width() - 12.0;
        ui.allocate_ui_with_layout(vec2(w, 0.0), Layout::top_down(Align::Min), |ui| {
            ui.set_width(w);
            ui.spacing_mut().item_spacing.y = 0.0;
            if !c.cfg.sport.coach.enabled {
                return self.off(ui, c);
            }
            self.load(c);
            let time = ui.input(|i| i.time);
            if !(0.0..60.0).contains(&(time - self.told)) || self.told == 0.0 {
                self.told = time;
                self.loader.reload();
                c.run(|s| {
                    backend::coach_seen(s);
                    Ok(())
                });
            }
            widgets::repaint_in(ui.ctx(), 60.0);
            let Some(seen) = self.seen.take() else { return };
            self.coach(ui, c, &seen);
            ui.add_space(32.0);
            self.races(ui, c, &seen);
            self.seen = Some(seen);
        });
    }

    /// The face next to the bubble, or above it on a narrow window.
    fn talk(ui: &mut Ui, look: Look, add: impl FnOnce(&mut Ui)) {
        ui.add_space(8.0);
        if ui.available_width() < 560.0 {
            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 112.0), Sense::hover());
            let at = Rect::from_min_size(row.min + vec2(8.0, 0.0), Vec2::splat(112.0));
            face_of(&mut ui.new_child(UiBuilder::new().max_rect(at)), "tab", 112.0, look);
            ui.add_space(20.0);
            bubble(ui, at.center(), true, add);
            return;
        }
        let side = if ui.available_width() < WIDE { 120.0 } else { 152.0 };
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 28.0;
            let top = ui.cursor().min;
            face_of(ui, "tab", side, look);
            ui.vertical(|ui| bubble(ui, top + Vec2::splat(side * 0.5), false, add));
        });
    }

    fn off(&mut self, ui: &mut Ui, c: &mut Ctx<'_>) {
        let s = Theme::get(ui.ctx()).scheme;
        let (mut on, mut to_ai) = (false, false);
        Self::talk(ui, Look::Mood(Mood::Sleepy), |ui| {
            says(ui, &s, tr("coach_hi_im_your_coach"), tr("coach_i_look_for_races_and_say"));
            ui.add_space(12.0);
            widgets::muted(ui, tr("coach_it_gets_your_workouts_and_reads"));
            widgets::muted(ui, &format!("{}: {}.", tr("settings_who_does_the_work"), ai::who(c.cfg)));
            ui.add_space(16.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(8.0);
                on = btn(ui, tr("coach_turn_on"), Some(Icon::AutoAwesome), Style::Filled, true).clicked();
                to_ai = btn(ui, tr("settings_ai_settings"), None, Style::Text, true).clicked();
            });
        });
        if on {
            c.run(|s| {
                setup::save_now(s, |sport| sport.coach.enabled = true)?;
                backend::work(s, By::Hand, None)
            });
        }
        if to_ai {
            ai::show_it(ui, c);
        }
    }

    fn coach(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, seen: &CoachView) {
        let s = Theme::get(ui.ctx()).scheme;
        let (now, tz) = (clock::now_ts(), c.cfg.tz_spec());
        let mut ask = false;
        Self::talk(ui, look(Some(seen)), |ui| {
            if seen.at_work == Some(Job::Word) {
                return says(ui, &s, tr("coach_im_looking_at_your_training"), tr("coach_it_takes_a_minute_or_two"));
            }
            match &seen.word {
                Some(word) => self.word(ui, &s, word, seen),
                None => says(ui, &s, tr("coach_hi_im_your_coach"), tr("coach_ask_me_how_it_goes")),
            }
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let label = if seen.word.is_some() { tr("coach_ask_again") } else { tr("coach_ask_the_coach") };
                ask = btn(ui, label, Some(Icon::AutoAwesome), Style::Tonal, seen.at_work.is_none()).clicked();
                if let Some(word) = &seen.word {
                    widgets::muted(ui, &tr!("coach_said_by_an_ai", time = moment(word.at, now, tz)));
                }
            });
        });
        if ask {
            c.run(|s| backend::coach_work(s, Job::Word));
        }
        let Some(failed) = seen.failed.as_ref().filter(|_| seen.at_work.is_none()) else { return };
        ui.add_space(GAP);
        let mut to_ai = false;
        section(ui, None, None, |ui| {
            badge_row(ui, Badge::soft(ui, Icon::Warning), tr("coach_the_coach_couldnt_do_it"), None, Some(&failed.text), |ui| {
                to_ai = btn(ui, tr("settings_ai_settings"), None, Style::Tonal, true).clicked();
                if !failed.details.is_empty() && btn(ui, tr("meals_details"), None, Style::Text, true).clicked() {
                    self.details = !self.details;
                }
            });
            if self.details && !failed.details.is_empty() {
                item(ui, false, |ui| ui.add(egui::Label::new(egui::RichText::new(&failed.details).monospace().color(s.on_surface_variant)).wrap()));
            }
        });
        if to_ai {
            ai::show_it(ui, c);
        }
    }

    fn word(&self, ui: &mut Ui, s: &ColorScheme, word: &Word, seen: &CoachView) {
        says(ui, s, &word.headline, &word.text);
        ui.add_space(14.0);
        let step = |ui: &mut Ui, icon: Icon, title: &str, what: &str| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                ui.add(icon.widget(false, s.primary, 20.0));
                ui.vertical(|ui| {
                    ui.label(TypeRole::LabelLarge.emphasized().rich(title, s.primary));
                    widgets::text(ui, TypeRole::BodyLarge, what, s.on_surface);
                });
            });
        };
        step(ui, Icon::ArrowForward, tr("coach_next_step"), &word.next);
        if let Some(race) = word.race.as_ref().and_then(|page| seen.races.iter().find(|r| r.page == *page)) {
            ui.add_space(8.0);
            step(ui, Icon::Run, tr("coach_coachs_pick"), &format!("{} · {}", race.name, days(race)));
        }
    }

    fn races(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, seen: &CoachView) {
        let s = Theme::get(ui.ctx()).scheme;
        let (now, tz) = (clock::now_ts(), c.cfg.tz_spec());
        let searching = seen.at_work == Some(Job::Races);
        let mut find = false;
        ui.horizontal(|ui| {
            ui.label(TypeRole::TitleLarge.emphasized().rich(tr("coach_races"), s.on_surface));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                find = btn(ui, tr("coach_find_races"), Some(Icon::Search), Style::Tonal, seen.at_work.is_none()).clicked();
            });
        });
        ui.add_space(4.0);
        if !seen.near.is_empty() {
            widgets::text(ui, TypeRole::BodyMedium, &tr!("coach_where_place", place = seen.near), s.on_surface);
        }
        if searching || seen.checking {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.add(LoadingIndicator::new().size(28.0));
                widgets::muted(ui, if searching { tr("coach_looking_for_races_it_takes") } else { tr("coach_checking_which_have_places") });
            });
        } else if let Some(looked) = seen.looked {
            let next = seen.next.map_or_else(String::new, |day| format!(" {}", tr!("coach_next_time", day = date_label(&day.to_string()))));
            widgets::muted(ui, &format!("{}{next}", tr!("coach_looked_for", time = moment(looked, now, tz))));
        }
        ui.add_space(GAP);
        if seen.races.is_empty() && !searching && !seen.checking {
            let (title, words) = if seen.looked.is_some() { (tr("coach_no_races_with_places"), tr("coach_try_another_place_or_distance")) } else { (tr("coach_no_races_yet"), tr("coach_press_find_races")) };
            egui::Frame::new().fill(s.surface_container_low).corner_radius(RADIUS).inner_margin(24).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(TypeRole::TitleMedium.emphasized().rich(title, s.on_surface));
                ui.add_space(4.0);
                widgets::muted(ui, words);
            });
        }
        let opening = self.opening.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let pick = seen.word.as_ref().and_then(|w| w.race.as_deref());
        let w = ui.available_width();
        let cols = (((w + GAP) / (CARD + GAP)) as usize).max(1);
        let card_w = (w - GAP * (cols - 1) as f32) / cols as f32;
        let mut open = None;
        for (row, races) in seen.races.chunks(cols).enumerate() {
            let cards: Vec<Card<'_>> = races.iter().map(|r| Card::new(ui, &s, r, card_w, now, tz)).collect();
            let h = cards.iter().map(Card::height).fold(0.0, f32::max);
            let (all, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
            for (i, card) in cards.iter().enumerate() {
                let rect = Rect::from_min_size(all.min + vec2((card_w + GAP) * i as f32, 0.0), vec2(card_w, h));
                let page = &card.race.page;
                if card.show(ui, &s, rect, row * cols + i, pick == Some(page), opening.as_ref() == Some(page)) && opening.is_none() {
                    open = Some(page.clone());
                }
            }
            ui.add_space(GAP);
        }
        if !seen.races.is_empty() {
            widgets::muted(ui, tr("coach_only_races_with_places_left"));
        }
        if find {
            c.run(|s| backend::coach_work(s, Job::Races));
        }
        if let Some(page) = open {
            // Its pages are read once more first: that takes seconds.
            let opening = self.opening.clone();
            *opening.lock().unwrap_or_else(|e| e.into_inner()) = Some(page.clone());
            c.run(move |s| {
                let opened = backend::coach_open(s, &page);
                *opening.lock().unwrap_or_else(|e| e.into_inner()) = None;
                opened
            });
        }
    }
}

/// A race: its picture with the day on it, then these lines under it.
struct Card<'a> {
    race: &'a Race,
    lines: [(Option<Icon>, Text); 4],
    picture: Vec2,
}

impl<'a> Card<'a> {
    fn new(ui: &Ui, s: &ColorScheme, race: &'a Race, width: f32, now: Ts, tz: TzSpec) -> Self {
        let w = width - 36.0;
        let small = TypeRole::BodyMedium.style();
        let checked = tr!("coach_places_checked", time = moment(race.checked, now, tz));
        let last = match race.until {
            Some(until) => format!("{} · {checked}", tr!("coach_entries_until", day = format!("{} {}", until.day(), month_short(until.month())))),
            None => checked,
        };
        Self {
            race,
            lines: [
                (None, lines(ui, TypeRole::TitleMedium.emphasized(), &race.name, s.on_surface, w, 2)),
                (Some(Icon::Pin), lines(ui, small, &race.place, s.on_surface_variant, w - 24.0, 1)),
                (Some(Icon::Run), lines(ui, small, &race.distances_line(), s.on_surface_variant, w - 24.0, 2)),
                (None, lines(ui, TypeRole::BodySmall.style(), &last, s.on_surface_variant, w, 2)),
            ],
            picture: vec2(width - EDGE * 2.0, ((width - EDGE * 2.0) * PICTURE).round()),
        }
    }

    fn height(&self) -> f32 {
        EDGE + self.picture.y + 12.0 + self.lines.iter().map(|(_, t)| t.size().y + 4.0).sum::<f32>() + 14.0
    }

    /// True after a click.
    fn show(&self, ui: &mut Ui, s: &ColorScheme, rect: Rect, i: usize, pick: bool, opening: bool) -> bool {
        if !ui.is_rect_visible(rect) {
            return false;
        }
        let race = self.race;
        let resp = click_interact(ui, rect, Id::new(("cm-race", &race.page, race.date)));
        let round = CornerRadius::same(RADIUS as u8);
        ui.painter().rect_filled(rect, round, s.surface_container);
        let picture = Rect::from_min_size(rect.min + Vec2::splat(EDGE), self.picture);
        let inner = RADIUS - EDGE;
        let mut child = ui.new_child(UiBuilder::new().max_rect(picture));
        if !photos::of_a_site(&mut child, &race.photos, picture.size(), inner as u8) {
            let (name, svg) = DRAWN[i % DRAWN.len()];
            egui::Image::from_bytes(name, svg).fit_to_exact_size(picture.size()).maintain_aspect_ratio(false).corner_radius(inner).paint_at(ui, picture);
        }
        let days = days(race);
        let tag = |t: &str, icon: Option<Icon>, low: bool, bg: Color32, fg: Color32| {
            let t = text(ui, TypeRole::LabelLarge.emphasized(), t, fg, f32::INFINITY);
            let lead = if icon.is_some() { 22.0 } else { 0.0 };
            let size = vec2(t.size().x + lead + 24.0, 32.0);
            let min = if low { pos2(picture.left() + 10.0, picture.bottom() - 10.0 - size.y) } else { pos2(picture.right() - 10.0 - size.x, picture.top() + 10.0) };
            let at = Rect::from_min_size(min, size);
            ui.painter().rect_filled(at, 12.0, bg);
            if let Some(icon) = icon {
                icon.widget(true, fg, 18.0).paint_at(ui, Rect::from_center_size(pos2(at.left() + 20.0, at.center().y), Vec2::splat(18.0)));
            }
            t.paint(ui.painter(), pos2(at.left() + 12.0 + lead, at.center().y - t.size().y * 0.5), fg);
        };
        tag(&days, None, false, s.surface, s.on_surface);
        if pick {
            tag(tr("coach_coachs_pick"), Some(Icon::AutoAwesome), true, s.primary, s.on_primary);
        }
        let mut y = picture.bottom() + 12.0;
        for (icon, t) in &self.lines {
            let x = rect.left() + 18.0;
            if let Some(icon) = icon {
                icon.widget(false, s.on_surface_variant, 18.0).paint_at(ui, Rect::from_min_size(pos2(x, y + 1.0), Vec2::splat(18.0)));
            }
            t.paint(ui.painter(), pos2(if icon.is_some() { x + 24.0 } else { x }, y), s.on_surface);
            y += t.size().y + 4.0;
        }
        state_layer(ui, &resp, rect, round, s.on_surface);
        if resp.has_focus() {
            ui.painter().rect_stroke(rect, round, Stroke::new(3.0, s.secondary), egui::StrokeKind::Outside);
        }
        if opening {
            ui.painter().rect_filled(picture, inner, with_opacity(s.scrim, 0.4));
            ui.new_child(UiBuilder::new().max_rect(Rect::from_center_size(picture.center(), Vec2::splat(56.0)))).add(LoadingIndicator::new().contained(true).size(56.0));
        }
        resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, format!("{}. {days}. {}. {}", race.name, race.place, race.distances_line())));
        resp.clicked()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_days_of_a_race_are_short() {
        let race = |from: &str, to: Option<&str>| -> Race {
            serde_json::from_value(serde_json::json!({ "name": "", "date": from, "last_day": to, "place": "", "page": "", "open": [], "pages": {}, "found": 0, "checked": 0 })).unwrap()
        };
        assert_eq!(days(&race("2027-05-15", None)), "15 мая 2027");
        assert_eq!(days(&race("2027-05-01", Some("2027-05-02"))), "1–2 мая 2027");
        assert_eq!(days(&race("2027-04-30", Some("2027-05-01"))), "30 апр – 1 мая 2027");
    }
}
