//! Sport's settings: the workouts, the reminders, the coach and the iPhone's link, with the steps to
//! put it into the iPhone's Shortcuts app and what came from there, as it comes.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use clockmanage_backend::coach::CoachView;
use clockmanage_backend::sport::{self as backend, SportView};
use clockmanage_backend::{app, iphone, Shared};
use clockmanage_core::clock::{self, Ts, TzSpec, MIN, SEC};
use clockmanage_core::coach::{EVERY_DAYS, KM};
use clockmanage_core::i18n::tr;
use clockmanage_core::races::Distance;
use clockmanage_core::sport::{Meant, Signal, Sport as SportCfg};
use clockmanage_core::tr;
use egui::{vec2, Align, Id, Layout, Ui};
use nikgob_md3e::components::{FilterChip, Style};
use nikgob_md3e::{Icon, Theme, TypeRole};

use crate::app::Ctx;
use crate::screens::meals::{heading, text_box};
use crate::screens::settings::week::weekday;
use crate::screens::settings::{self, ai, badge_row, btn, code_line, field, item, row, section, segmented, stepper, switch, time_field, Badge, Step, READABLE};
use crate::screens::Route;
use crate::widgets::{self, dur};

/// So many of the iPhone's last signals show.
const SIGNALS: usize = 6;

/// One config save at a time: each applies its change to the newest config.
static SAVING: Mutex<()> = Mutex::new(());

#[derive(Default)]
pub struct Setup {
    edits: HashMap<String, String>,
    /// The link and its QR code.
    qr: Option<(String, String)>,
    /// "New link" was pressed: it asks once more.
    replace: bool,
    /// Opened to set the iPhone up: scrolls to it.
    pub to_link: bool,
    /// Opened to change where races are looked for: the same.
    pub to_coach: bool,
    /// When the backend was last told that the link is on the screen.
    told: f64,
}

fn save(c: &Ctx<'_>, f: impl FnOnce(&mut SportCfg) + Send + 'static) {
    c.run(move |s| save_now(s, f));
}

/// [`save`] for a job that goes on with the saved settings. Never on the UI thread.
pub fn save_now(s: &Arc<Shared>, f: impl FnOnce(&mut SportCfg)) -> Result<(), String> {
    let _one = SAVING.lock().unwrap_or_else(|e| e.into_inner());
    let mut cfg = app::get_config(s);
    f(&mut cfg.sport);
    app::save_config(s, cfg).map(|_| ())
}

/// "18:32:07", with the date when it wasn't today.
pub fn moment(at: Ts, now: Ts, tz: TzSpec) -> String {
    let t = clock::local(at, tz);
    let today = t.date_naive() == clock::local_date(now, tz);
    t.format(if today { "%H:%M:%S" } else { "%d.%m %H:%M" }).to_string()
}

/// What the PC made of a signal.
pub fn meaning(s: &Signal) -> String {
    match s.meant {
        Meant::Arrived => tr("sport_you_arrived"),
        Meant::Left => tr("sport_you_left"),
        Meant::Passed => tr("sport_left_within_20_minutes"),
        Meant::Going => tr("sport_on_the_way"),
        Meant::Same => tr("sport_said_before"),
        Meant::Alone => tr("sport_left_without_an_arrival"),
        Meant::Opened => tr("sport_the_link_works_add_a_word"),
        Meant::Unknown => return tr!("sport_unknown_word", word = s.word),
    }
    .into()
}

impl Setup {
    /// True when it is time to ask the backend for a new view.
    pub fn show(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, seen: &SportView, coach: Option<&CoachView>) -> bool {
        // As wide as the settings.
        let w = (ui.available_width() - 12.0).min(READABLE);
        ui.allocate_ui_with_layout(vec2(w, 0.0), Layout::top_down(Align::Min), |ui| {
            ui.set_width(w);
            ui.spacing_mut().item_spacing.y = 0.0;
            self.workouts(ui, c);
            self.reminders(ui, c);
            self.coach(ui, c, coach);
            self.link(ui, c, seen);
        });
        // The PC looks more often while somebody waits here for the first signal.
        let time = ui.input(|i| i.time);
        let tell = !(0.0..5.0).contains(&(time - self.told));
        if tell {
            self.told = time;
            c.run(|s| {
                backend::sport_setup(s);
                Ok(())
            });
        }
        widgets::repaint_in(ui.ctx(), 5.0);
        tell
    }

    fn workouts(&mut self, ui: &mut Ui, c: &Ctx<'_>) {
        let cfg = &c.cfg.sport;
        section(ui, Some(tr("sport_workouts")), None, |ui| {
            item(ui, false, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                    for i in 0..7 {
                        if ui.add(FilterChip::new(weekday(i), cfg.days[i]).id_salt(("cm-sport-wd", i))).clicked() {
                            if cfg.days[i] && cfg.days.iter().filter(|d| **d).count() == 1 {
                                c.say(tr("sport_one_workout_day_at_least"));
                            } else {
                                let on = !cfg.days[i];
                                save(c, move |s| s.days[i] = on);
                            }
                        }
                    }
                });
            });
            row(ui, tr("sport_place"), None, Some(tr("sport_what_the_reminders_call_it")), |ui| {
                let buf = self.edits.entry("place".into()).or_insert_with(|| cfg.place.clone());
                let r = field(ui, Id::new("cm-sport-place"), buf, 200.0, None, true);
                if r.lost_focus() {
                    let place = std::mem::take(buf);
                    self.edits.remove("place");
                    if place != cfg.place {
                        save(c, move |s| s.place = place);
                    }
                } else if !r.has_focus() {
                    buf.clone_from(&cfg.place);
                }
            });
            row(ui, tr("log_time"), None, Some(tr("sport_come_any_time_in_between")), |ui| {
                let size = vec2(2.0 * 112.0 + 28.0, 40.0);
                ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if let Some(min) = time_field(ui, &mut self.edits, "sport-time", cfg.time_min, true) {
                        // A start after the end takes the end along.
                        save(c, move |s| (s.time_min, s.until_min) = (min, if min > s.until_min { min + s.until_min - s.time_min } else { s.until_min }));
                    }
                    ui.add_sized(vec2(12.0, 40.0), egui::Label::new("–"));
                    match time_field(ui, &mut self.edits, "sport-until", cfg.until_min, true) {
                        Some(min) if min < cfg.time_min => c.say(tr("sport_the_end_comes_after_the_start")),
                        Some(min) => save(c, move |s| s.until_min = min),
                        None => {}
                    }
                });
            });
            row(ui, tr("sport_workout_length"), None, Some(tr("sport_the_ring_fills_in_this_time")), |ui| {
                if let Some(n) = stepper(ui, "sport-min", cfg.minutes, &Step { min: 30, max: 240, step: 15, unit: tr("overlay_min"), ceil: 240 }) {
                    save(c, move |s| s.minutes = n);
                }
            });
            let about = if cfg.coach.enabled { tr("coach_every_monday_it_compares") } else { tr("sport_days_with_a_workout") };
            row(ui, tr("sport_goal_a_week"), None, Some(about), |ui| {
                if let Some(n) = stepper(ui, "sport-goal", cfg.goal, &Step { min: 1, max: 7, step: 1, unit: "", ceil: 7 }) {
                    save(c, move |s| s.goal = n);
                }
            });
        });
    }

    fn reminders(&mut self, ui: &mut Ui, c: &mut Ctx<'_>) {
        let cfg = &c.cfg.sport;
        let paired = c.cfg.iphone.subscription.is_some();
        let mut pair = false;
        section(ui, Some(tr("sport_reminders")), Some(tr("sport_they_stop_once_the_iphone_says")), |ui| {
            row(ui, tr("sport_reminder"), None, Some(tr("sport_before_the_workout_time_to_pack")), |ui| {
                if let Some(n) = stepper(ui, "sport-lead", cfg.lead_min, &Step { min: 5, max: 120, step: 5, unit: tr("overlay_min"), ceil: 120 }) {
                    save(c, move |s| s.lead_min = n);
                }
            });
            let (title, desc) = if cfg.repeat { (tr("sport_repeat_every"), tr("sport_until_you_arrive_skip_or_press")) } else { (tr("sport_repeat"), tr("sport_only_one_reminder_comes")) };
            row(ui, title, None, Some(desc), |ui| {
                if let Some(on) = switch(ui, "sport-repeat-on", cfg.repeat, tr("sport_repeat"), None, true) {
                    save(c, move |s| s.repeat = on);
                }
                if cfg.repeat {
                    if let Some(n) = stepper(ui, "sport-repeat", cfg.repeat_min, &Step { min: 5, max: 60, step: 5, unit: tr("overlay_min"), ceil: 60 }) {
                        save(c, move |s| s.repeat_min = n);
                    }
                }
            });
            let desc = if cfg.pc_alarm { tr("sport_a_card_over_everything") } else { tr("sport_only_a_notification") };
            badge_row(ui, Badge::soft(ui, Icon::Alarm), tr("sport_alarm_on_the_pc"), None, Some(desc), |ui| {
                if let Some(on) = switch(ui, "sport-alarm", cfg.pc_alarm, tr("sport_alarm_on_the_pc"), None, true) {
                    save(c, move |s| s.pc_alarm = on);
                }
            });
            let desc = if paired { tr("sport_from_the_pc_to_the_paired") } else { tr("sport_pair_the_iphone_first") };
            badge_row(ui, Badge::soft(ui, Icon::Phone), tr("sport_notifications_on_the_iphone"), None, Some(desc), |ui| {
                pair = !paired && btn(ui, tr("app_open"), None, Style::Text, true).clicked();
            });
        });
        if pair {
            *c.navigate = Some(Route::Settings);
        }
    }

    fn coach(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, seen: Option<&CoachView>) {
        let (cfg, address) = (&c.cfg.sport.coach, &c.cfg.address);
        let mut to = None;
        if std::mem::take(&mut self.to_coach) {
            ui.scroll_to_cursor(Some(Align::TOP));
        }
        section(ui, Some(tr("coach_coach_and_races")), Some(tr("coach_it_gets_about_where_you_live")), |ui| {
            let desc = if cfg.enabled { tr("coach_it_works_by_itself_and_tells") } else { tr("coach_while_it_is_off_nothing_runs") };
            badge_row(ui, Badge::soft(ui, Icon::AutoAwesome), tr("coach_ai_coach"), None, Some(desc), |ui| {
                if let Some(on) = switch(ui, "sport-coach", cfg.enabled, tr("coach_ai_coach"), None, true) {
                    save(c, move |s| s.coach.enabled = on);
                }
            });
            if !cfg.enabled {
                return;
            }
            let (about, label) = match seen {
                _ if address.at.is_some() => (address.place.clone(), tr("today_change")),
                Some(CoachView { home: Some(town), .. }) => (tr!("coach_no_address_yet_so_around", town = town.full()), tr("main_settings")),
                _ => (seen.map(|v| v.around.clone()).unwrap_or_default(), tr("main_settings")),
            };
            row(ui, tr("settings_address"), None, Some(&about), |ui| {
                if btn(ui, label, None, Style::Text, true).clicked() {
                    to = Some("address");
                }
            });
            row(ui, tr("coach_not_farther_than_km"), None, Some(tr("coach_in_a_straight_line")), |ui| {
                let names = KM.map(|km| km.to_string());
                let all: Vec<_> = KM.into_iter().zip(&names).map(|(km, name)| (km, name.as_str(), None, true)).collect();
                if let Some(km) = segmented(ui, "sport-coach-km", cfg.km, &all) {
                    save(c, move |s| s.coach.km = km);
                }
            });
            row(ui, tr("coach_how_often_to_look"), None, None, |ui| {
                let names = [tr("coach_day"), tr("coach_3_days"), tr("log_week"), tr("coach_2_weeks"), tr("coach_month")];
                let all: Vec<_> = EVERY_DAYS.into_iter().zip(names).map(|(n, name)| (n, name, None, true)).collect();
                if let Some(n) = segmented(ui, "sport-coach-days", cfg.every_days, &all) {
                    save(c, move |s| s.coach.every_days = n);
                }
            });
            row(ui, tr("coach_distances"), None, None, |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                // Right to left.
                for d in Distance::ALL.into_iter().rev() {
                    let on = cfg.distances.contains(&d);
                    if ui.add(FilterChip::new(d.label(), on).id_salt(("cm-sport-distance", d))).clicked() {
                        if on && cfg.distances.len() == 1 {
                            c.say(tr("coach_one_distance_at_least"));
                        } else {
                            save(c, move |s| if on { s.coach.distances.retain(|x| *x != d) } else { s.coach.distances.push(d) });
                        }
                    }
                }
            });
            item(ui, false, |ui| {
                heading(ui, tr("coach_about_you"), tr("coach_your_goal_how_long_you_have"));
                ui.add_space(12.0);
                let buf = self.edits.entry("about".into()).or_insert_with(|| cfg.about.clone());
                let r = text_box(ui, "about", buf, 3);
                if !r.has_focus() {
                    let about = self.edits.remove("about").unwrap_or_default();
                    if about != cfg.about {
                        save(c, move |s| s.coach.about = about);
                    }
                }
            });
            row(ui, tr("settings_who_does_the_work"), None, Some(ai::who(c.cfg)), |ui| {
                if btn(ui, tr("settings_ai_settings"), None, Style::Text, true).clicked() {
                    to = Some("ai");
                }
            });
        });
        if let Some(at) = to {
            settings::show_it(ui, c, at);
        }
    }

    /// The link with the steps to put it into the iPhone, and what came through it.
    fn link(&mut self, ui: &mut Ui, c: &Ctx<'_>, seen: &SportView) {
        let link = c.cfg.sport.link();
        if self.qr.as_ref().is_none_or(|(of, _)| *of != link) {
            self.qr = Some((link.clone(), iphone::qr_svg(&link)));
        }
        let s = Theme::get(ui.ctx()).scheme;
        if std::mem::take(&mut self.to_link) {
            ui.scroll_to_cursor(Some(Align::TOP));
        }
        section(ui, Some(tr("sport_iphone_arrival_and_departure")), Some(tr("sport_two_automations_tell_the_pc")), |ui| {
            item(ui, false, |ui| {
                let steps = |ui: &mut Ui| {
                    ui.spacing_mut().item_spacing.y = 10.0;
                    let all = [tr("sport_step_link"), tr("sport_step_new"), tr("sport_step_run"), tr("sport_step_word"), tr("sport_step_leave")];
                    for (i, step) in all.into_iter().enumerate() {
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            ui.label(TypeRole::BodyMedium.emphasized().rich(format!("{}.", i + 1), s.primary));
                            widgets::text(ui, TypeRole::BodyMedium, step, s.on_surface);
                        });
                    }
                };
                let code = |ui: &mut Ui| {
                    if let Some((_, svg)) = &self.qr {
                        // The picture is cached by its name, so the name has the link in it.
                        let name = format!("bytes://cm-sport-qr-{}.svg", c.cfg.sport.topic);
                        ui.add(egui::Image::from_bytes(name, svg.clone().into_bytes()).fit_to_exact_size(vec2(180.0, 180.0)).corner_radius(8).alt_text(tr("sport_copy_the_link")));
                    }
                };
                if ui.available_width() >= 480.0 {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 24.0;
                        code(ui);
                        ui.vertical(steps);
                    });
                } else {
                    ui.vertical(steps);
                    ui.add_space(16.0);
                    code(ui);
                }
            });
            item(ui, false, |ui| {
                ui.label(TypeRole::BodyMedium.style().rich(tr("sport_the_link_is_secret"), s.on_surface_variant));
                ui.add_space(8.0);
                code_line(ui, c, &link, tr("sport_copy_the_link"), "sport");
            });
            self.signals(ui, c, seen);
            let mut guide = false;
            row(ui, tr("sport_step_by_step_guide"), None, Some(tr("sport_with_pictures_and_what_to_do")), |ui| {
                guide = btn(ui, tr("app_open"), Some(Icon::Open), Style::Text, true).clicked();
            });
            if guide {
                c.run(|_| backend::sport_guide());
            }
            row(ui, tr("sport_new_link"), None, Some(tr("sport_the_old_one_stops_working")), |ui| {
                if !self.replace {
                    self.replace = btn(ui, tr("sport_new_link"), None, Style::Text, true).clicked();
                    return;
                }
                if btn(ui, tr("sport_replace"), None, Style::Tonal, true).clicked() {
                    self.replace = false;
                    c.run(|s| {
                        backend::sport_new_link(s);
                        Ok(())
                    });
                }
                if btn(ui, tr("ui_cancel"), None, Style::Text, true).clicked() {
                    self.replace = false;
                }
            });
        });
    }

    fn signals(&self, ui: &mut Ui, c: &Ctx<'_>, seen: &SportView) {
        let s = Theme::get(ui.ctx()).scheme;
        let (tz, now) = (c.cfg.tz_spec(), clock::now_ts());
        item(ui, false, |ui| {
            ui.label(TypeRole::BodyLarge.style().rich(tr("sport_what_came_from_the_iphone"), s.on_surface));
            match (&seen.error, seen.looked) {
                (Some(e), _) => _ = widgets::text(ui, TypeRole::BodyMedium, e, s.error),
                (None, Some(at)) => _ = widgets::muted(ui, &tr!("sport_checked_at", time = moment(at, now, tz))),
                (None, None) => _ = widgets::muted(ui, tr("sport_not_checked_yet")),
            }
            ui.add_space(12.0);
            if seen.journal.signals.is_empty() {
                widgets::muted(ui, tr("sport_nothing_yet_press_play"));
            }
            for l in seen.journal.signals.iter().rev().take(SIGNALS) {
                let (icon, color) = match l.meant {
                    Meant::Arrived | Meant::Left | Meant::Going => (Icon::Check, s.primary),
                    Meant::Unknown | Meant::Alone => (Icon::Warning, s.error),
                    Meant::Opened | Meant::Passed | Meant::Same => (Icon::Info, s.on_surface_variant),
                };
                let late = (l.got - l.at).max(0);
                let late = if late < 2 * MIN { format!("{} {}", late / SEC, tr("settings_s")) } else { dur(late) };
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    ui.add(icon.widget(false, color, 20.0));
                    ui.vertical(|ui| {
                        widgets::text(ui, TypeRole::BodyMedium, &meaning(l), s.on_surface);
                        widgets::text(ui, TypeRole::BodySmall, &tr!("sport_sent_at_arrived_in", time = moment(l.at, now, tz), delay = late), s.on_surface_variant);
                    });
                });
                ui.add_space(8.0);
            }
        });
    }
}
