//! Sport: today's workout on a card like the timer's, with a ring and the presses of the moment;
//! the week and its goal, the iPhone's last signal and the last workouts. The second tab has the
//! coach and the races (`running`), the third one the settings and the iPhone's link (`setup`).

mod face;
mod running;
mod setup;

use clockmanage_backend::sport::{self as backend, Act, SportView};
use clockmanage_core::chrono::{Datelike, Duration, NaiveDate};
use clockmanage_core::clock::{self, Ts, TzSpec, MIN};
use clockmanage_core::i18n::tr;
use clockmanage_core::sport::{self, By, Journal, Mark, Month, Overview, Sport as SportCfg, State, Visit};
use clockmanage_core::tr;
use egui::epaint::PathShape;
use egui::{pos2, vec2, Align, Color32, Context, Id, Layout, Margin, Rect, Sense, Shape, Stroke, Ui, Vec2, WidgetInfo, WidgetType};
use nikgob_md3e::components::{anim, paint, Dialog, FilterChip, IconButton, Radii, Size, Style, TextField};
use nikgob_md3e::{lerp_color, ColorScheme, Icon, Theme, TypeRole};

use super::dialogs::actions;
use super::log::{date_label, month_short};
use super::segmented::{segmented, Part};
use super::settings::week::weekday;
use super::settings::{badge_row, btn, hm, item, parse_hm, section, sections_id, Badge};
use super::today::art::{self, Art};
use super::today::btn::{Big, Look};
use super::today::dial::{self, Ctl, Slot};
use super::today::{centered, linear, GAP, WIDE};
use crate::app::{Ctx, Loader};
use crate::widgets::{self, dur, mmss};

/// So many of the last workouts show.
const RECENT: usize = 8;

#[derive(Clone, Copy, Default, PartialEq, Hash, Debug)]
enum Tab {
    #[default]
    Today,
    Running,
    Settings,
}

#[derive(Default)]
pub struct Sport {
    loader: Loader<SportView>,
    seen: Option<SportView>,
    tab: Tab,
    running: running::Running,
    setup: setup::Setup,
    log: LogDialog,
    fix: FixDialog,
    /// What the card showed last, and when that changed (egui's clock).
    state: Option<State>,
    changed: f64,
}

/// A press on the card.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Press {
    Act(Act),
    Log,
}

/// What the card shows.
struct Hero {
    bg: Color32,
    fg: Color32,
    /// Its buttons take the card's own pair of colours.
    colored: bool,
    radius: f32,
    /// A picture in place of the ring and the time.
    art: Option<Art>,
    /// How full the ring is; `None`: there is nothing to wait for.
    ring: Option<f32>,
    state: &'static str,
    big: String,
    title: String,
    sub: String,
    press: Vec<(Press, &'static str, Icon, Look, Big, Slot)>,
}

fn hero_of(cfg: &SportCfg, j: &Journal, o: &Overview, tz: TzSpec, now: Ts, s: &ColorScheme) -> Hero {
    use Press::Act as P;
    let (place, time) = (&cfg.place, cfg.time());
    let there = |look, slot| (P(Act::There), tr("sport_im_there"), Icon::Pin, look, Big::Lg, slot);
    let skip = (P(Act::Skip), tr("sport_skip_today"), Icon::Skip, Look::Text, Big::Lg, Slot::Row);
    let next = || tr!("sport_next_workout", day = weekday(o.next.weekday().num_days_from_monday() as usize), time = time);
    let hero = Hero {
        bg: s.surface_container,
        fg: s.on_surface,
        colored: false,
        radius: 28.0,
        art: None,
        ring: None,
        state: "",
        big: String::new(),
        title: String::new(),
        sub: String::new(),
        press: vec![],
    };
    match o.state {
        State::Rest => Hero { art: Some(Art::Rest), title: tr("sport_rest_day").into(), sub: next(), press: vec![there(Look::Tonal, Slot::Main)], ..hero },
        State::Planned => Hero {
            art: Some(Art::Gym),
            title: tr!("sport_place_today", place = place, time = time),
            sub: tr!("sport_a_reminder_comes_at", time = clock::hm(o.starts - i64::from(cfg.lead_min) * MIN, tz)),
            press: vec![there(Look::Tonal, Slot::Main), skip],
            ..hero
        },
        State::Soon | State::Window => {
            let (from, to, label) = match o.state {
                State::Soon => (o.starts - i64::from(cfg.lead_min) * MIN, o.starts, tr("sport_starts_in")),
                _ => (o.starts, o.until, tr("sport_time_left")),
            };
            Hero {
                bg: s.primary_container,
                fg: s.on_primary_container,
                colored: true,
                radius: 48.0,
                ring: Some((now - from) as f32 / (to - from) as f32),
                state: label,
                big: mmss(to - now),
                title: tr("sport_time_to_go").into(),
                sub: if cfg.repeat { format!("{}. {}", cfg.title(), tr!("sport_a_reminder_comes_every", min = cfg.repeat_min)) } else { cfg.title() },
                press: vec![(P(Act::Going), tr("sport_im_going"), Icon::Run, Look::Filled, Big::Xl, Slot::Main), there(Look::Tonal, Slot::Row), skip],
                ..hero
            }
        }
        State::Going => Hero {
            bg: s.primary_container,
            fg: s.on_primary_container,
            colored: true,
            art: Some(Art::Gym),
            title: tr("sport_on_the_way").into(),
            sub: if cfg.repeat { tr("sport_reminders_wait_for_30_minutes").into() } else { cfg.title() },
            press: vec![(P(Act::There), tr("sport_im_there"), Icon::Pin, Look::Filled, Big::Xl, Slot::Main), skip],
            ..hero
        },
        State::Late => Hero {
            bg: s.error_container,
            fg: s.on_error_container,
            colored: true,
            state: tr("sport_late_by"),
            big: mmss(now - o.until),
            title: cfg.title(),
            sub: tr("sport_no_arrival_yet_still_going").into(),
            press: vec![(P(Act::Going), tr("sport_on_my_way"), Icon::Run, Look::Filled, Big::Xl, Slot::Main), there(Look::Tonal, Slot::Row), skip],
            ..hero
        },
        State::Gym => {
            let (from, by) = j.open().map_or((now, By::Iphone), |v| (v.from, v.start));
            Hero {
                bg: s.tertiary_container,
                fg: s.on_tertiary_container,
                colored: true,
                ring: Some((now - from) as f32 / (i64::from(cfg.minutes) * MIN) as f32),
                state: tr("sport_at_the_gym"),
                big: mmss(now - from),
                title: tr!("sport_place_since", place = place, time = clock::hm(from, tz)),
                sub: if by == By::Iphone { tr("sport_the_iphone_said_you_arrived") } else { tr("sport_you_checked_in_by_hand") }.into(),
                press: vec![
                    (P(Act::Done), tr("sport_im_done"), Icon::Check, Look::Filled, Big::Xl, Slot::Main),
                    (P(Act::NotThere), tr("sport_im_not_there"), Icon::Close, Look::Text, Big::Lg, Slot::Row),
                ],
                ..hero
            }
        }
        State::Done => {
            let v = o.visit.clone().unwrap_or_default();
            let (from, to) = (clock::hm(v.from, tz), clock::hm(v.to.unwrap_or(now), tz));
            Hero {
                bg: s.secondary_container,
                fg: s.on_secondary_container,
                colored: true,
                art: Some(Art::Day(true)),
                title: tr!("sport_workout_done", time = dur(v.len(now))),
                sub: tr!("sport_from_to_of_this_week", from = from, to = to, done = o.done, goal = cfg.goal),
                ..hero
            }
        }
        State::Skipped => Hero {
            art: Some(Art::Rest),
            title: tr("sport_skipped_today").into(),
            sub: next(),
            press: vec![(P(Act::Undo), tr("blocking_undo"), Icon::Refresh, Look::Tonal, Big::Lg, Slot::Main)],
            ..hero
        },
        State::Missed => Hero {
            art: Some(Art::Gym),
            title: tr("sport_the_workout_time_is_over").into(),
            sub: tr("sport_no_arrival_came_log_it").into(),
            press: vec![(Press::Log, tr("sport_log_a_workout"), Icon::Add, Look::Tonal, Big::Lg, Slot::Main), there(Look::Text, Slot::Row)],
            ..hero
        },
    }
}

/// How hard a workout was, of 10, in a word.
pub fn level(effort: u8) -> &'static str {
    match effort {
        0..=2 => tr("sport_easy"),
        3..=4 => tr("sport_normal"),
        5..=7 => tr("sport_hard"),
        _ => tr("sport_all_out"),
    }
}

/// "How hard was it?": the picked one is filled. `Some(effort)` after a click on another.
fn effort(ui: &mut Ui, cur: Option<u8>) -> Option<u8> {
    ui.spacing_mut().item_spacing = Vec2::splat(8.0);
    let mut out = None;
    for n in sport::EFFORTS {
        if ui.add(FilterChip::new(level(n), cur == Some(n)).one_of().id_salt(("cm-sport-effort", n))).clicked() && cur != Some(n) {
            out = Some(n);
        }
    }
    out
}

/// A row in the middle of the width; how wide it is comes from the pass before.
fn middle<R>(ui: &mut Ui, id: Id, add: impl FnOnce(&mut Ui) -> R) -> R {
    let was: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(0.0);
    ui.horizontal(|ui| {
        ui.add_space(((ui.available_width() - was) * 0.5).max(0.0));
        let r = ui.scope(add);
        let w = r.response.rect.width();
        if (w - was).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(id, w));
            ui.ctx().request_discard("a row to the middle");
        }
        r.inner
    })
    .inner
}

/// When and how: "18:40–20:05 · by hand".
fn when(v: &Visit, tz: TzSpec, now: Ts) -> String {
    let by = if v.start == By::Guess || v.end == By::Guess {
        tr("sport_the_time_is_a_guess")
    } else if v.start == By::Iphone || v.end == By::Iphone {
        "iPhone"
    } else {
        tr("sport_by_hand")
    };
    format!("{}–{} · {by}", clock::hm(v.from, tz), clock::hm(v.to.unwrap_or(now), tz))
}

impl Sport {
    pub fn entered(&mut self) {
        self.loader.reload();
        self.running.entered();
    }

    pub fn show(&mut self, ui: &mut Ui, c: &mut Ctx<'_>) {
        if let Some(Ok(v)) = self.loader.get(c, |s| Ok(backend::sport_state(s))).and_then(|mut g| g.take()) {
            self.seen = Some(v);
        }
        let ctx = ui.ctx().clone();
        let add = c.top_actions(ui, |ui| btn(ui, tr("sport_log_a_workout"), Some(Icon::Add), Style::Tonal, true).clicked());
        if add {
            self.log.open(&c.cfg.sport);
        }
        let tabs = [Part::new(tr("main_today")), Part::new(tr("sport_running")), Part::new(tr("main_settings"))];
        if let Some(i) = segmented(ui, Id::new("cm-sport-tabs"), &tabs, self.tab as usize) {
            self.tab = [Tab::Today, Tab::Running, Tab::Settings][i];
            crate::photos::retry(ui);
        }
        ui.add_space(GAP);
        if let Some(seen) = self.seen.take() {
            egui::ScrollArea::vertical().id_salt(("cm-sport", self.tab)).auto_shrink([false, false]).show(ui, |ui| {
                ui.data_mut(|d| d.insert_temp(sections_id(), 0u32));
                match self.tab {
                    Tab::Today => self.today(ui, c, &seen),
                    Tab::Running => {
                        if self.running.show(ui, c) {
                            (self.tab, self.setup.to_coach) = (Tab::Settings, true);
                        }
                    }
                    Tab::Settings => {
                        let coach = if c.cfg.sport.coach.enabled { self.running.load(c) } else { None };
                        if self.setup.show(ui, c, &seen, coach) {
                            self.loader.reload();
                        }
                    }
                }
                ui.add_space(24.0);
            });
            self.seen = Some(seen);
        }
        self.log.show(&ctx, c);
        self.fix.show(&ctx, c);
    }

    fn today(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, seen: &SportView) {
        let now = clock::now_ts();
        let o = seen.journal.overview(&c.cfg.sport, c.cfg.tz_spec(), now);
        // The seconds run while there is something to count; the rest changes by the minute.
        let counting = matches!(o.state, State::Soon | State::Window | State::Late | State::Gym);
        widgets::repaint_in(ui.ctx(), if counting { (1000 - now % 1000) as f64 / 1000.0 } else { 20.0 });
        let w = ui.available_width();
        if w < WIDE {
            self.hero(ui, c, seen, &o, now);
            ui.add_space(GAP);
            self.side(ui, c, seen, &o, now);
            return;
        }
        // The timer screen's columns: 1.25fr for the card, 1fr (at least 300) for the rest.
        let side_w = ((w - GAP) / 2.25).max(300.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            let col = Layout::top_down(Align::Min);
            ui.allocate_ui_with_layout(vec2(w - GAP - side_w, 0.0), col, |ui| {
                ui.set_width(w - GAP - side_w);
                self.hero(ui, c, seen, &o, now);
            });
            ui.allocate_ui_with_layout(vec2(side_w, 0.0), col, |ui| {
                ui.set_width(side_w);
                self.side(ui, c, seen, &o, now);
            });
        });
    }

    fn hero(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, seen: &SportView, o: &Overview, now: Ts) {
        let ctx = ui.ctx().clone();
        let theme = Theme::get(&ctx);
        let (s, motion) = (theme.scheme, theme.motion);
        let cfg = &c.cfg.sport;
        let h = hero_of(cfg, &seen.journal, o, c.cfg.tz_spec(), now, &s);
        let id = Id::new("cm-sport-hero");
        let bg = anim::color(&ctx, id.with("bg"), h.bg, motion.default_effects);
        let fg = anim::color(&ctx, id.with("fg"), h.fg, motion.default_effects);
        let radius = anim::f32(&ctx, id.with("r"), h.radius, motion.slow_spatial);
        let back = ui.painter().add(Shape::Noop);
        let mut pressed = None;
        let frame = egui::Frame::new().inner_margin(Margin { left: 24, right: 24, top: 20, bottom: 28 });
        let resp = frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let top = ui.cursor().top();
            let days: Vec<&str> = (0..7).filter(|i| cfg.days[*i]).map(weekday).collect();
            ui.horizontal(|ui| {
                ui.set_min_height(40.0);
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.add(Icon::Fitness.widget(false, fg, 20.0));
                let line = format!("{} · {} · {}", cfg.place, days.join(", "), cfg.time());
                ui.add(egui::Label::new(TypeRole::LabelLarge.emphasized().rich(line, fg)).wrap());
            });
            ui.add_space(20.0);
            let d = ui.available_width().min(340.0);
            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), d), Sense::hover());
            let rect = Rect::from_center_size(row.center(), Vec2::splat(d));
            match h.art {
                Some(a) => art::show(ui, rect, a, widgets::doodle::Ink { fg, bg, tertiary: s.tertiary }),
                None => {
                    if let Some(frac) = h.ring {
                        dial::ring(ui, rect, frac.clamp(0.0, 1.0), true, fg, lerp_color(bg, fg, 0.16));
                    }
                    let over = o.state == State::Late;
                    let big_color = if over { s.error } else { fg };
                    dial::face(ui, rect, &dial::Face { state: h.state, big: &h.big, small: false, color: fg, big_color, big_alpha: 1.0, pulse: over });
                }
            }
            ui.add_space(16.0);
            centered(ui, &h.title, TypeRole::HeadlineMedium.style(), fg, 1.0, 0.0);
            ui.add_space(2.0);
            centered(ui, &h.sub, TypeRole::BodyLarge.style(), fg, 0.8, 0.0);
            if let (State::Done, Some(v)) = (o.state, &o.visit) {
                ui.add_space(20.0);
                centered(ui, tr("sport_how_hard_was_it"), TypeRole::LabelLarge.emphasized(), fg, 1.0, 0.0);
                ui.add_space(8.0);
                // On a plain ground: the picked chip has the card's own colour.
                let ground = egui::Frame::new().fill(s.surface).corner_radius(24).inner_margin(12);
                let picked = if ui.available_width() < 440.0 {
                    ground.show(ui, |ui| ui.horizontal_wrapped(|ui| effort(ui, v.effort)).inner).inner
                } else {
                    middle(ui, id.with("effort"), |ui| ground.show(ui, |ui| effort(ui, v.effort)).inner)
                };
                // Not the second click of a double one on "I'm done", as below.
                if let Some(n) = picked.filter(|_| ui.input(|i| i.time) - self.changed > 0.5) {
                    let from = v.from;
                    c.run(move |s| backend::sport_rate(s, from, n));
                }
            }
            // The presses, at the bottom of a card at least 520 tall, as on the timer's.
            let ctls: Vec<Ctl> = h.press.iter().map(|(p, label, icon, look, big, slot)| Ctl { key: format!("{p:?}"), label: (*label).into(), icon: *icon, look: *look, big: *big, slot: *slot }).collect();
            let used = ui.cursor().top() - top;
            ui.add_space((520.0 - 48.0 - used - dial::height(ui, &ctls, ui.available_width())).max(16.0));
            pressed = dial::controls(ui, &ctls, h.colored.then_some((h.bg, h.fg)), &|_| None).map(|i| h.press[i].0);
        });
        let points = paint::rounded_rect_points(resp.response.rect, Radii::all(radius));
        ui.painter().set(back, Shape::Path(PathShape::convex_polygon(points, bg, Stroke::NONE)));
        // The second click of a double one isn't meant for the button that has just come in place
        // of the first.
        let time = ctx.input(|i| i.time);
        if self.state.replace(o.state).is_some_and(|was| was != o.state) {
            self.changed = time;
        }
        match pressed.filter(|_| time - self.changed > 0.5) {
            Some(Press::Act(a)) => c.run(move |s| {
                backend::sport_act(s, a);
                Ok(())
            }),
            Some(Press::Log) => self.log.open(&c.cfg.sport),
            None => {}
        }
    }

    fn side(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, seen: &SportView, o: &Overview, now: Ts) {
        let s = Theme::get(ui.ctx()).scheme;
        let (cfg, tz) = (&c.cfg.sport, c.cfg.tz_spec());
        if cfg.coach.enabled && self.running.brief(ui, c) {
            self.tab = Tab::Running;
        }
        section(ui, None, None, |ui| {
            item(ui, false, |ui| {
                ui.horizontal(|ui| {
                    ui.label(TypeRole::TitleLarge.style().rich(tr("sport_this_week"), s.on_surface));
                    if o.streak > 0 {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(TypeRole::LabelLarge.emphasized().rich(tr!("sport_weeks_in_a_row", n = o.streak), s.primary));
                        });
                    }
                });
                ui.add_space(12.0);
                week(ui, o, &cfg.time(), &s);
                ui.add_space(16.0);
                ui.label(TypeRole::LabelLarge.emphasized().rich(tr!("sport_workouts_of", done = o.done, goal = cfg.goal), s.on_surface_variant));
                ui.add_space(8.0);
                linear(ui, Id::new("cm-sport-goal"), o.done as f32 / cfg.goal as f32, ui.available_width());
            });
            // The first week alone says nothing more than the row above.
            if o.months.iter().map(|m| m.weeks.len()).sum::<usize>() > 1 {
                item(ui, false, |ui| months(ui, &o.months, cfg.goal, &s));
            }
        });
        section(ui, None, None, |ui| {
            let last = seen.journal.signals.last();
            let title = last.map_or_else(|| tr("sport_no_signal_yet").into(), |l| tr!("sport_last_signal", time = setup::moment(l.at, now, tz)));
            let mut open = false;
            badge_row(ui, Badge::soft(ui, Icon::Phone), &title, None, last.map(setup::meaning).as_deref(), |ui| {
                open = btn(ui, tr("sport_set_up"), None, Style::Text, true).clicked();
            });
            if open {
                (self.tab, self.setup.to_link) = (Tab::Settings, true);
            }
        });
        section(ui, None, None, |ui| {
            let done: Vec<&Visit> = seen.journal.visits.iter().rev().filter(|v| v.to.is_some() && v.counts(now)).take(RECENT).collect();
            item(ui, false, |ui| {
                ui.label(TypeRole::TitleLarge.style().rich(tr("sport_recent_workouts"), s.on_surface));
                if done.is_empty() {
                    ui.add_space(4.0);
                    widgets::muted(ui, tr("sport_none_yet"));
                }
            });
            for v in done {
                let name = if v.name.is_empty() { String::new() } else { format!("{} · ", v.name) };
                let title = format!("{} · {name}{}", date_label(&clock::local_date(v.from, tz).to_string()), dur(v.len(now)));
                let icon = if v.start == By::Iphone { Icon::Phone } else { Icon::Check };
                badge_row(ui, Badge::soft(ui, icon), &title, None, Some(&when(v, tz, now)), |ui| {
                    if ui.add(IconButton::new(Icon::Edit).size(Size::S).id_salt(("cm-sport-fix", v.from)).tooltip(tr("sport_correct_a_workout"))).clicked() {
                        self.fix.open(v, tz);
                    }
                });
            }
        });
    }
}

/// Monday to Sunday: done, skipped or planned; today has a frame.
fn week(ui: &mut Ui, o: &Overview, time: &str, s: &ColorScheme) {
    const SPACE: f32 = 6.0;
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 72.0), Sense::hover());
    let w = (row.width() - SPACE * 6.0) / 7.0;
    for (i, mark) in o.week.iter().enumerate() {
        let r = Rect::from_min_size(pos2(row.left() + (w + SPACE) * i as f32, row.top()), vec2(w, row.height()));
        let soft = lerp_color(s.surface_container_high, s.primary, 0.12);
        let (fill, icon, says) = match mark {
            Mark::Done => (s.primary_container, Some(Icon::Check), tr("art_done")),
            Mark::Skipped => (Color32::TRANSPARENT, Some(Icon::Close), tr("sport_skipped")),
            Mark::Planned => (soft, Some(Icon::Fitness), time),
            Mark::None => (Color32::TRANSPARENT, None, ""),
        };
        let fg = if *mark == Mark::Done { s.on_primary_container } else { s.on_surface };
        let line = if i == o.today { Stroke::new(2.0, s.primary) } else { Stroke::new(1.0, s.outline_variant) };
        ui.painter().rect(r, 16.0, fill, line, egui::StrokeKind::Inside);
        let g = ui.painter().layout_job(TypeRole::LabelMedium.emphasized().job(weekday(i), fg));
        ui.painter().galley(pos2(r.center().x - g.size().x * 0.5, r.top() + 12.0), g, fg);
        if let Some(icon) = icon {
            icon.widget(false, fg, 20.0).paint_at(ui, Rect::from_center_size(pos2(r.center().x, r.bottom() - 22.0), Vec2::splat(20.0)));
        }
        let resp = ui.interact(r, Id::new(("cm-sport-day", i)), Sense::hover());
        resp.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, format!("{} {says}", weekday(i))));
    }
}

/// The months, the newest first: in each of their weeks the days with a workout, filled when the
/// goal was met; this week has a frame.
fn months(ui: &mut Ui, months: &[Month], goal: u32, s: &ColorScheme) {
    const NAME: f32 = 44.0;
    ui.horizontal(|ui| {
        ui.label(TypeRole::TitleMedium.style().rich(tr("sport_workouts_by_week"), s.on_surface));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(TypeRole::LabelMedium.style().rich(tr("sport_goal_met"), s.on_surface_variant)));
    });
    for m in months.iter().rev() {
        ui.add_space(8.0);
        let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
        let name = month_short(m.first.month());
        let met = if m.of > 0 { tr!("sport_met_of", met = m.met, of = m.of) } else { "–".into() };
        let put = |t: &str, role: TypeRole, color: Color32, x: f32, align: f32| {
            let g = ui.painter().layout_job(role.emphasized().job(t, color));
            ui.painter().galley(pos2(x - g.size().x * align, row.center().y - g.size().y * 0.5), g, color);
        };
        put(name, TypeRole::LabelLarge, s.on_surface, row.left(), 0.0);
        put(&met, TypeRole::LabelLarge, s.on_surface_variant, row.right(), 1.0);
        let w = (row.width() - NAME - 60.0) / 5.0;
        for (i, days) in m.weeks.iter().enumerate() {
            let r = Rect::from_min_size(pos2(row.left() + NAME + w * i as f32, row.top()), vec2(w - 6.0, row.height()));
            let (fill, fg) = match *days {
                0 => (Color32::TRANSPARENT, s.on_surface_variant),
                n if n >= goal => (s.primary_container, s.on_primary_container),
                _ => (lerp_color(s.surface_container_high, s.primary, 0.12), s.on_surface),
            };
            let line = if m.going && i + 1 == m.weeks.len() { Stroke::new(2.0, s.primary) } else { Stroke::new(1.0, s.outline_variant) };
            ui.painter().rect(r, 10.0, fill, line, egui::StrokeKind::Inside);
            put(&days.to_string(), TypeRole::LabelMedium, fg, r.center().x, 0.5);
        }
        let weeks = m.weeks.iter().map(u32::to_string).collect::<Vec<_>>().join(", ");
        resp.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, format!("{name}: {weeks}. {}: {met}", tr("sport_goal_met"))));
    }
}

/// "Log a workout": what it was, how long and on which day; today's ended just now.
#[derive(Default)]
struct LogDialog {
    open: bool,
    /// How many days ago it was.
    ago: i64,
    name: String,
    minutes: String,
    focus: bool,
}

impl LogDialog {
    fn open(&mut self, cfg: &SportCfg) {
        *self = Self { open: true, minutes: cfg.minutes.to_string(), focus: true, ..Self::default() };
    }

    fn show(&mut self, ctx: &Context, c: &Ctx<'_>) {
        let (shown, mut open, mut save) = (self.open, self.open, false);
        let day = |ago| clock::local_date(clock::now_ts(), c.cfg.tz_spec()) - Duration::days(ago);
        let when = if self.ago == 0 { tr("sport_it_ended_just_now").into() } else { tr!("sport_it_began_at_the_usual_time", time = hm(c.cfg.sport.time_min)) };
        let out = Dialog::new("cm-sport-log", tr("sport_log_a_workout")).supporting(when).show_with(ctx, &mut open, |ui| {
            ui.add_space(16.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(8.0);
                for ago in 0..7 {
                    let label = if ago == 0 { tr("main_today") } else { weekday(day(ago).weekday().num_days_from_monday() as usize) };
                    if ui.add(FilterChip::new(label, self.ago == ago).one_of().id_salt(("cm-sport-ago", ago))).clicked() {
                        self.ago = ago;
                    }
                }
            });
            ui.add_space(16.0);
            let half = ((ui.available_width() - 16.0) * 0.5).max(120.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                let focus = shown && std::mem::take(&mut self.focus);
                let name = TextField::new(&mut self.name, tr("log_what")).placeholder(&c.cfg.sport.place).outlined().width(half).request_focus(focus).id_salt("cm-sport-name").show(ui);
                let minutes = TextField::new(&mut self.minutes, tr("settings_minutes")).outlined().width(half).id_salt("cm-sport-min").show(ui);
                save = name.submitted || minutes.submitted;
            });
            match actions(ui, "cm-sport-log-act", &[(tr("ui_cancel"), None, Look::Text, true), (tr("sport_log_it"), Some(Icon::Check), Look::Filled, true)], false, false) {
                Some(0) => self.open = false,
                Some(_) => save = true,
                None => {}
            }
        });
        if !shown {
            return;
        }
        if save {
            match self.minutes.trim().parse::<i64>().ok().filter(|m| sport::LOG_MIN.contains(m)) {
                Some(m) => {
                    let (name, day) = (std::mem::take(&mut self.name), (self.ago > 0).then(|| day(self.ago)));
                    c.run(move |s| backend::sport_log(s, &name, m, day));
                    self.open = false;
                }
                None => c.say(tr("sport_a_workout_is_5_to_600")),
            }
        }
        self.open &= !out.dismissed;
        if !self.open {
            ctx.request_repaint();
        }
    }
}

/// "Correct a workout": when it began and ended, or that there was none.
#[derive(Default)]
struct FixDialog {
    open: bool,
    visit: Visit,
    date: NaiveDate,
    start: String,
    end: String,
}

impl FixDialog {
    fn open(&mut self, v: &Visit, tz: TzSpec) {
        let (start, end) = (clock::hm(v.from, tz), clock::hm(v.to.unwrap_or(v.from), tz));
        *self = Self { open: true, visit: v.clone(), date: clock::local_date(v.from, tz), start, end };
    }

    /// The typed times. One not touched keeps its seconds; an end before the start is the next
    /// day's.
    fn times(&self, tz: TzSpec) -> Option<(Ts, Ts)> {
        let at = |text: &str, date| Some(clock::date_minute(date, tz, parse_hm(text)?));
        let (from, to) = (self.visit.from, self.visit.to?);
        let start = if self.start == clock::hm(from, tz) { from } else { at(&self.start, self.date)? };
        if self.end == clock::hm(to, tz) && to > start {
            return Some((start, to));
        }
        let end = at(&self.end, self.date)?;
        Some((start, if end > start { end } else { at(&self.end, self.date + Duration::days(1))? }))
    }

    fn show(&mut self, ctx: &Context, c: &Ctx<'_>) {
        let (shown, mut open, mut save) = (self.open, self.open, false);
        let from = self.visit.from;
        let out = Dialog::new("cm-sport-fix", tr("sport_correct_a_workout")).supporting(date_label(&self.date.to_string())).show_with(ctx, &mut open, |ui| {
            ui.add_space(16.0);
            let half = ((ui.available_width() - 16.0) * 0.5).max(120.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                let start = TextField::new(&mut self.start, tr("sport_arrival")).outlined().width(half).id_salt("cm-sport-from").show(ui);
                let end = TextField::new(&mut self.end, tr("sport_departure")).outlined().width(half).id_salt("cm-sport-to").show(ui);
                save = start.submitted || end.submitted;
            });
            ui.add_space(16.0);
            ui.horizontal_wrapped(|ui| {
                if let Some(n) = effort(ui, self.visit.effort) {
                    self.visit.effort = Some(n);
                }
            });
            let acts = [(tr("plan_remove"), Some(Icon::Delete), Look::Text, true), (tr("ui_cancel"), None, Look::Text, true), (tr("overlay_save"), Some(Icon::Check), Look::Filled, true)];
            match actions(ui, "cm-sport-fix-act", &acts, false, false) {
                Some(0) => {
                    c.run(move |s| {
                        backend::sport_remove(s, from);
                        Ok(())
                    });
                    self.open = false;
                }
                Some(1) => self.open = false,
                Some(_) => save = true,
                None => {}
            }
        });
        if !shown {
            return;
        }
        if save {
            let times = self.times(c.cfg.tz_spec()).ok_or_else(|| tr("sport_times_look_like").to_owned());
            match times.and_then(|(start, end)| self.visit.corrected(start, end, clock::now_ts())) {
                Ok(v) => {
                    c.run(move |s| {
                        if let Some(n) = v.effort {
                            backend::sport_rate(s, from, n)?;
                        }
                        backend::sport_correct(s, from, v.from, v.to.unwrap_or(v.from))
                    });
                    self.open = false;
                }
                Err(e) => c.say(e),
            }
        }
        self.open &= !out.dismissed;
        if !self.open {
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_corrected_time_keeps_its_seconds_and_crosses_midnight() {
        let tz = TzSpec::Fixed(180);
        let date = NaiveDate::from_ymd_opt(2026, 9, 28).unwrap();
        let at = |d: i64, h: u32, m: u32| clock::date_minute(date + Duration::days(d), tz, h * 60 + m);
        let v = Visit { from: at(0, 22, 40) + 7_000, to: Some(at(0, 23, 50) + 9_000), ..Visit::default() };
        let mut d = FixDialog::default();
        d.open(&v, tz);
        assert_eq!(d.times(tz), Some((v.from, v.to.unwrap())));
        d.end = "0:15".into();
        assert_eq!(d.times(tz), Some((v.from, at(1, 0, 15))));
        d.start = "22".into();
        assert_eq!(d.times(tz), Some((at(0, 22, 0), at(1, 0, 15))));
        d.start = "soon".into();
        assert_eq!(d.times(tz), None);
        // It ended after midnight already: the same time stays on that day.
        d.open(&Visit { to: Some(at(1, 0, 20)), ..v }, tz);
        assert_eq!(d.times(tz), Some((v.from, at(1, 0, 20))));
    }
}
