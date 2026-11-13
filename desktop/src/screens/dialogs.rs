//! Modal dialogs several screens open: the segment picker, emergency access, the day end.

use clockmanage_backend::app::{self, SegmentPick};
use clockmanage_core::config::SegmentType;
use clockmanage_core::i18n::tr;
use clockmanage_core::tr;
use egui::{Context, Ui};
use nikgob_md3e::components::{Button, Dialog, DialogAction, FilterChip, InputChip, Size, Style, TextField};
use nikgob_md3e::{Icon, Theme, TypeRole};

use crate::app::Ctx;
use crate::widgets;

/// One picked segment, its length changeable before the start.
#[derive(Clone)]
struct Pick {
    name: String,
    minutes: u32,
    max: u32,
    prep: u32,
    stopwatch: bool,
}

/// "Отрезок": pick one or several (lunch → nap); they run one after another, each with "−" /
/// "+" (5 minutes, up to its type's limit) and until when it runs. While a segment runs the
/// picks go to its queue; during a work part they start instead of the break after it.
#[derive(Default)]
pub struct SegmentDialog {
    open: bool,
    picks: Vec<Pick>,
    stopwatch: bool,
}

impl SegmentDialog {
    pub fn open(&mut self) {
        self.open = true;
        self.picks.clear();
        self.stopwatch = false;
    }

    pub fn show(&mut self, ctx: &Context, c: &Ctx<'_>) {
        if !self.open {
            return;
        }
        let v = &c.snap.view;
        let tz = c.snap.meta.tz_offset_min;
        let running = v.phase.kind == "segment";
        let work = v.phase.kind == "work";
        let headline = if running || work { tr("dialog_add_to_the_queue") } else { tr("config_segment") };
        let supporting = if work {
            tr("dialog_starts_after_this_part_instead")
        } else if running {
            tr("dialog_starts_right_after_the_current_one")
        } else {
            tr("dialog_several_in_a_row_form_a")
        };
        let ok_label = if running || work { tr("dialog_queue") } else { tr("overlay_start") };
        // Where the picks start: after the running segment / part and the queue, or now.
        let start_at = v.phase.queued.last().map(|q| q.ends_at).or(if running || work { v.phase.ends_at } else { None }).unwrap_or(v.now);
        let types: Vec<SegmentType> = c.snap.meta.segments.clone();
        let mut open = self.open;
        let mut drop: Option<usize> = None;
        let out = Dialog::new("cm-segment", headline)
            .icon(Icon::Coffee)
            .supporting(supporting)
            .action(tr("ui_cancel"))
            .action_with(DialogAction::new(ok_label).enabled(!self.picks.is_empty()))
            .max_width(560.0)
            .show_with(ctx, &mut open, |ui| {
                let s = Theme::get(ui.ctx()).scheme;
                // What already waits behind the running segment: each can be taken out.
                if !v.phase.queue.is_empty() {
                    widgets::muted(ui, tr("dialog_already_queued"));
                    ui.horizontal_wrapped(|ui| {
                        for (i, q) in v.phase.queue.iter().enumerate() {
                            if InputChip::new(q.clone()).removable(true).id_salt(("q", i)).show(ui).removed {
                                drop = Some(i);
                            }
                        }
                    });
                    ui.add_space(8.0);
                }
                ui.horizontal(|ui| {
                    if ui.add(FilterChip::new(tr("dialog_timed"), !self.stopwatch).icon(Icon::Schedule).one_of()).clicked() {
                        self.stopwatch = false;
                    }
                    if ui.add(FilterChip::new(tr("dialog_untimed"), self.stopwatch).icon(Icon::Timer).one_of()).clicked() {
                        self.stopwatch = true;
                    }
                });
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    for t in &types {
                        let icon = if t.alarm { Icon::Alarm } else if t.open_access { Icon::Restaurant } else { Icon::Coffee };
                        let label = tr!("dialog_type_minutes", name = t.name, minutes = t.minutes);
                        if ui.add(Button::new(label).icon(icon).style(Style::Tonal).size(Size::S)).clicked() {
                            let prep = if self.stopwatch { 0 } else { t.prep() };
                            self.picks.push(Pick { name: t.name.clone(), minutes: t.minutes, max: t.max(), prep, stopwatch: self.stopwatch });
                        }
                    }
                });
                ui.add_space(12.0);
                if self.picks.is_empty() {
                    widgets::muted(ui, if self.stopwatch { tr("dialog_a_stopwatch_counting_up_no_end") } else { tr("dialog_tap_a_type_several_are_fine") });
                }
                let mut at = start_at;
                let mut remove = None;
                for (i, p) in self.picks.iter_mut().enumerate() {
                    at += i64::from(if p.stopwatch { 0 } else { p.prep } + p.minutes) * 60_000;
                    ui.horizontal(|ui| {
                        let name = if p.stopwatch { format!("{} {}", p.name, tr("mini_untimed")) } else { tr!("dialog_type_minutes", name = p.name, minutes = p.minutes) };
                        ui.label(TypeRole::TitleSmall.style().rich(name, s.on_surface));
                        if !p.stopwatch {
                            ui.label(TypeRole::BodySmall.style().rich(tr!("dialog_until", time = widgets::hm(at, tz)), s.on_surface_variant));
                            let less = ui.add(nikgob_md3e::components::IconButton::new(Icon::Remove).size(Size::Xs).enabled(p.minutes > 5).tooltip(tr!("today_minus_min", min = 5)));
                            let more = ui.add(nikgob_md3e::components::IconButton::new(Icon::Add).size(Size::Xs).enabled(p.minutes < p.max).tooltip(tr!("today_plus_min", min = 5)));
                            if less.clicked() {
                                p.minutes = (p.minutes.div_ceil(5) * 5).saturating_sub(5).max(5);
                            }
                            if more.clicked() {
                                p.minutes = (p.minutes / 5 * 5 + 5).min(p.max);
                            }
                        }
                        if ui.add(nikgob_md3e::components::IconButton::new(Icon::Close).size(Size::Xs).tooltip(tr("blocking_remove"))).clicked() {
                            remove = Some(i);
                        }
                    });
                }
                if let Some(i) = remove {
                    self.picks.remove(i);
                }
            });
        if let Some(i) = drop {
            c.run(move |s| app::drop_queued(s, i));
        }
        if out.action == Some(1) {
            let items: Vec<SegmentPick> = self.picks.iter().map(|p| SegmentPick { name: p.name.clone(), minutes: Some(p.minutes), stopwatch: p.stopwatch }).collect();
            let names = self.picks.iter().map(|p| p.name.clone()).collect::<Vec<_>>().join(" → ");
            let queued = running || work;
            c.run_say(move |s| {
                app::start_segments(s, items)?;
                Ok(names + if queued { tr("today_suffix_queued") } else { tr("today_countdown_started") })
            });
            open = false;
        }
        self.open = open;
    }
}

/// Emergency access: the long phrase from the settings opens everything for a few minutes.
#[derive(Default)]
pub struct EmergencyDialog {
    open: bool,
    phrase: String,
}

impl EmergencyDialog {
    pub fn open(&mut self) {
        self.open = true;
        self.phrase.clear();
    }

    pub fn show(&mut self, ctx: &Context, c: &Ctx<'_>) {
        if !self.open {
            return;
        }
        let cfg = c.cfg;
        let count = c.snap.view.emergency_count;
        let mut supporting = format!(
            "{} {} {}{}",
            tr("dialog_opens_everything_blocked_for"),
            cfg.emergency_min,
            tr("blocking_minutes"),
            tr("dialog_then_the_lock_comes_back_by")
        );
        if count > 0 {
            supporting += &tr!("dialog_time_s_today_already", count_today = count);
        }
        let mut open = self.open;
        let ok = normalize(&self.phrase) == normalize(&cfg.emergency_phrase);
        let phrase_hint = cfg.emergency_phrase.clone();
        let out = Dialog::new("cm-emergency", tr("blocking_emergency_access"))
            .icon(Icon::Warning)
            .supporting(supporting)
            .action(tr("ui_cancel"))
            .action_with(DialogAction::new(tr("android_main_open_access")).enabled(ok))
            .max_width(560.0)
            .show_with(ctx, &mut open, |ui| {
                let s = Theme::get(ui.ctx()).scheme;
                widgets::text(ui, TypeRole::BodyMedium, &phrase_hint, s.on_surface_variant);
                ui.add_space(8.0);
                let _ = TextField::new(&mut self.phrase, tr("android_main_emergency_phrase")).outlined().request_focus(true).show(ui);
            });
        if out.action == Some(1) {
            let phrase = self.phrase.clone();
            c.run(move |s| app::emergency(s, phrase).map(|_| ()));
            open = false;
        }
        self.open = open;
    }
}

/// The phrase as compared: case, spaces and «ё» don't matter (as in the backend).
fn normalize(s: &str) -> String {
    s.to_lowercase().replace('ё', "е").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A one-off day end for today: "HH:MM" typed in.
#[derive(Default)]
pub struct DayEndDialog {
    open: bool,
    time: String,
}

impl DayEndDialog {
    pub fn open(&mut self, now: &str) {
        self.open = true;
        self.time = now.to_owned();
    }

    pub fn show(&mut self, ctx: &Context, c: &Ctx<'_>) {
        if !self.open {
            return;
        }
        let v = &c.snap.view;
        let mut open = self.open;
        let supporting = format!("{} {}{}", tr("dialog_today_only_the_setting_stays"), v.day_end_base, tr("dialog_the_lock_the_timers_and_the"));
        let out = Dialog::new("cm-dayend", tr("dialog_day_end"))
            .icon(Icon::Alarm)
            .supporting(supporting)
            .action(tr("ui_cancel"))
            .action(tr("overlay_save"))
            .show_with(ctx, &mut open, |ui: &mut Ui| {
                let _ = TextField::new(&mut self.time, tr("dialog_day_end")).outlined().placeholder("23:00").show(ui);
            });
        if out.action == Some(1) {
            let time = self.time.trim().to_owned();
            c.run_say(move |s| {
                let r = app::set_day_end(s, time, None)?;
                let new = r.get("new").and_then(|x| x.as_str()).unwrap_or_default().to_owned();
                Ok(tr!("today_todays_day_end_settings_untouched", new = new, r = ""))
            });
            open = false;
        }
        self.open = open;
    }
}
