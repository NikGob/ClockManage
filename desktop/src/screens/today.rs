//! "Сегодня": the timer in its ring, what to press now, the lock, and today's plan.

use clockmanage_backend::app;
use clockmanage_core::clock::MIN;
use clockmanage_core::config::DayKind;
use clockmanage_core::i18n::tr;
use clockmanage_core::tr;
use clockmanage_core::view::View;
use egui::{Color32, Ui};
use nikgob_md3e::components::{Button, Menu, MenuItem, Size, Style, TextField};
use nikgob_md3e::{Icon, Theme, TypeRole};

use super::dialogs::{DayEndDialog, EmergencyDialog, SegmentDialog};
use super::Route;
use crate::app::Ctx;
use crate::widgets::{self, dur, hm, mmss};

#[derive(Default)]
pub struct Today {
    segment: SegmentDialog,
    emergency: EmergencyDialog,
    day_end: DayEndDialog,
    finish_open: bool,
    night_open: bool,
    note: String,
    note_for: Option<usize>,
}

/// One press on the timer card.
#[derive(Clone, Copy, PartialEq)]
enum Act {
    StartDay,
    Night,
    Pause,
    Resume,
    StartNext,
    Segment,
    EndSegment,
    BackStart,
    LayDown,
    Less,
    More,
    Extend,
    Mode,
    Undo,
    Finish,
    StopSingle,
}

impl Today {
    pub fn show(&mut self, ui: &mut Ui, c: &mut Ctx<'_>) {
        let v = c.snap.view.clone();
        let ctx = ui.ctx().clone();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let w = ui.available_width();
            let wide = w > 880.0;
            let hero_w = if wide { (w * 0.58).min(720.0) } else { w };
            if wide {
                ui.horizontal_top(|ui| {
                    // Columns: each one top to bottom (a child takes the row's left-to-right).
                    let col = egui::Layout::top_down(egui::Align::Min);
                    ui.allocate_ui_with_layout(egui::vec2(hero_w, 0.0), col, |ui| self.hero(ui, c, &v));
                    ui.add_space(16.0);
                    ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 0.0), col, |ui| self.side(ui, c, &v));
                });
            } else {
                self.hero(ui, c, &v);
                ui.add_space(16.0);
                self.side(ui, c, &v);
            }
            ui.add_space(24.0);
        });
        self.segment.show(&ctx, c);
        self.emergency.show(&ctx, c);
        self.day_end.show(&ctx, c);
        self.finish_dialog(&ctx, c, &v);
        self.night_dialog(&ctx, c, &v);
    }

    /// The card's colours by phase, as on the phone: waiting — primary, a break or a segment —
    /// tertiary, done — secondary.
    fn colors(ui: &Ui, v: &View) -> (Color32, Color32, Color32) {
        let s = Theme::get(ui.ctx()).scheme;
        match v.phase.kind.as_str() {
            "await" => (s.primary_container, s.on_primary_container, s.primary),
            "break" | "lunch_break" | "segment" => (s.tertiary_container, s.on_tertiary_container, s.tertiary),
            "done" => (s.secondary_container, s.on_secondary_container, s.secondary),
            _ => (s.surface_container, s.on_surface, s.primary),
        }
    }

    fn hero(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, v: &View) {
        let (bg, fg, accent) = Self::colors(ui, v);
        let s = Theme::get(ui.ctx()).scheme;
        widgets::surface(ui, bg, |ui| {
            self.lock_line(ui, c, v, fg);
            ui.add_space(8.0);
            let p = &v.phase;
            // The ring and what it says.
            let (frac, running, big, state) = dial(v);
            ui.vertical_centered(|ui| {
                let d = ui.available_width().min(320.0);
                let paused = p.paused;
                let active = if paused { s.outline } else { accent };
                let rect = widgets::ring(ui, d, frac, running && !paused, active, nikgob_md3e::with_opacity(fg, 0.14));
                let over = p.kind == "segment" && p.remaining_ms < 0 && !p.stopwatch;
                let big_color = if over { s.error } else { fg };
                let painter = ui.painter();
                let small = big.chars().count() > 6 || p.kind == "idle";
                let font = if small { TypeRole::DisplaySmall } else { TypeRole::DisplayLarge }.style();
                let mut font_id = font.font_id();
                if !small {
                    font_id.size = (d * 0.2).clamp(40.0, 72.0);
                }
                painter.text(rect.center() + egui::vec2(0.0, 6.0), egui::Align2::CENTER_CENTER, &big, font_id, big_color);
                painter.text(
                    rect.center() - egui::vec2(0.0, d * 0.17),
                    egui::Align2::CENTER_CENTER,
                    state.to_uppercase(),
                    TypeRole::LabelLarge.font_id(),
                    nikgob_md3e::with_opacity(fg, 0.75),
                );
                ui.add_space(12.0);
                let (title, sub) = titles(v);
                ui.label(TypeRole::HeadlineSmall.style().rich(title, fg));
                if !sub.is_empty() {
                    ui.label(TypeRole::BodyLarge.style().rich(sub, nikgob_md3e::with_opacity(fg, 0.8)));
                }
                ui.add_space(16.0);
                let acts = controls(v);
                ui.horizontal_wrapped(|ui| {
                    for (act, label, icon, style, size) in acts {
                        if ui.add(Button::new(label).icon(icon).style(style).size(size)).clicked() {
                            self.act(act, c, v);
                        }
                    }
                });
            });
        });
    }

    fn act(&mut self, a: Act, c: &mut Ctx<'_>, v: &View) {
        let p = &v.phase;
        match a {
            Act::StartDay => c.run(|s| app::start_day(s, None)),
            Act::Night => self.night_open = true,
            Act::Pause => c.run(app::pause),
            Act::Resume => c.run(app::resume),
            Act::StartNext => {
                let expect = p.kind.clone();
                c.run(move |s| app::start_next(s, Some(expect)));
            }
            Act::Segment => self.segment.open(),
            Act::EndSegment => c.run(app::end_segment),
            Act::BackStart => c.run(app::back_start),
            Act::LayDown => c.run(app::lay_down),
            Act::Less | Act::More => {
                let minutes = if a == Act::More { p.minutes + 10 } else { p.minutes.saturating_sub(5) };
                let (name, from, tz) = (p.title.clone(), p.ends_at.unwrap_or(v.now) - i64::from(p.minutes) * MIN, c.snap.meta.tz_offset_min);
                c.run_say(move |s| {
                    let got = app::set_segment_minutes(s, minutes)?;
                    Ok(tr!("today_segment_until", name = name, time = hm(from + i64::from(got) * MIN, tz)))
                });
            }
            Act::Extend => c.run(|s| app::extend_ended(s, 10)),
            Act::Mode => {
                let stopwatch = !p.stopwatch;
                c.run_say(move |s| {
                    app::set_segment_mode(s, stopwatch)?;
                    Ok(if stopwatch { tr("today_untimed_a_stopwatch_no_end_reminders") } else { tr("today_counting_down_again") }.to_string())
                });
            }
            Act::Undo => c.run(app::undo_skip),
            Act::Finish => self.finish_open = true,
            Act::StopSingle => c.run(app::stop_single),
        }
    }

    /// "Блокировка включена до 22:00", an open access counting down, the emergency button.
    fn lock_line(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, v: &View, fg: Color32) {
        let lk = &v.lock;
        let tz = c.snap.meta.tz_offset_min;
        let left = lk.until.map(|u| mmss(u - v.now)).unwrap_or_default();
        let end = end_label(v);
        let (icon, text, when) = match lk.reason.as_str() {
            "study" => (Icon::Lock, tr("app_tray_lock_on").to_string(), format!("{} {} {}", tr("today_until"), end, tr("today_or_until_the_plan_is_done"))),
            "single" => (Icon::Lock, tr("today_locked_for_the_timer").to_string(), String::new()),
            "focus" => (Icon::Lock, tr("app_focus_lock").to_string(), lk.focus_until.map(|f| format!("{} {}", tr("today_until"), hm(f, tz))).unwrap_or_default()),
            "autolock" => (Icon::Lock, tr("app_autolock_on").to_string(), tr("today_until_start_day").to_string()),
            "break_access" => (Icon::LockOpen, tr("today_break_between_blocks_access_open").to_string(), left.clone()),
            "emergency" => (Icon::LockOpen, tr("blocking_emergency_access").to_string(), left.clone()),
            "lunch_at_pc" => (Icon::LockOpen, tr("today_lunch_at_the_pc_access_open").to_string(), left.clone()),
            "segment_access" => (Icon::LockOpen, format!("{} — {}", v.phase.title, tr("today_access_open")), left.clone()),
            "not_started" => {
                let t = if v.study_day && v.after_day_end {
                    tr!("today_no_lock_after", v = end)
                } else if v.study_day && v.autolock.as_ref().is_some_and(|a| !a.on) {
                    tr!("today_the_lock_turns_on_at_or_with_start", time = v.autolock.as_ref().map(|a| a.time.clone()).unwrap_or_default())
                } else if v.study_day {
                    tr("today_the_lock_turns_on_with_start").to_string()
                } else if v.kind == DayKind::Off {
                    tr("today_day_off_no_lock").to_string()
                } else {
                    tr!("today_day_without_a_lock", kind = v.kind.label())
                };
                let when = if v.study_day && !v.after_day_end { format!("{} {} {}", tr("today_and_holds"), tr("today_until"), end) } else { String::new() };
                (Icon::LockOpen, t, when)
            }
            "completed" => (Icon::LockOpen, tr("today_all_blocks_done_the_lock_is").to_string(), String::new()),
            "day_end" => (Icon::LockOpen, tr!("today_no_lock_after", v = end), String::new()),
            _ => (Icon::LockOpen, if v.kind == DayKind::Off { tr("today_day_off_no_lock") } else { "" }.to_string(), String::new()),
        };
        ui.horizontal(|ui| {
            ui.add(icon.widget(lk.blocked, fg, 20.0));
            ui.label(TypeRole::TitleSmall.style().rich(text, fg));
            if !when.is_empty() {
                ui.label(TypeRole::BodyMedium.style().rich(when, nikgob_md3e::with_opacity(fg, 0.75)));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if lk.reason == "emergency" {
                    if ui.add(Button::new(tr("today_close_access")).style(Style::Text).size(Size::Xs)).clicked() {
                        c.run(app::end_access);
                    }
                } else if lk.base && lk.reason != "break_access" && v.can.emergency {
                    if ui.add(Button::new(tr("today_emergency")).icon(Icon::Warning).style(Style::Text).size(Size::Xs)).clicked() {
                        self.emergency.open();
                    }
                }
            });
        });
    }

    fn side(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, v: &View) {
        let s = Theme::get(ui.ctx()).scheme;
        // A pause during the lock: what stays closed.
        if let Some(p) = v.pause.as_ref().filter(|_| v.lock.base) {
            widgets::surface(ui, s.surface_container, |ui| {
                ui.horizontal(|ui| {
                    ui.add(Icon::Pause.widget(false, s.on_surface, 24.0));
                    ui.label(TypeRole::TitleMedium.style().rich(format!("{} {}", tr("mini_paused"), dur(p.paused_ms)), s.on_surface));
                });
                let note = if c.snap.meta.break_access && v.lock.focus_until.is_none() { tr("today_blocked_things_stay_closed_on_a") } else { tr("today_blocked_things_stay_closed_during_a") };
                widgets::muted(ui, note);
            });
            ui.add_space(12.0);
        }
        // The line for a closed block, when the card was dismissed.
        if let Some(pn) = &v.pending_note {
            if self.note_for != Some(pn.block) {
                self.note_for = Some(pn.block);
                self.note.clear();
            }
            let block = pn.block;
            widgets::surface(ui, s.surface_container, |ui| {
                ui.label(TypeRole::TitleMedium.style().rich(tr!("today_closed", name = pn.name), s.on_surface));
                ui.add_space(8.0);
                let out = TextField::new(&mut self.note, tr("today_what_was_boring_what_distracted_you")).outlined().show(ui);
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let save = ui.add(Button::new(tr("overlay_save")).icon(Icon::Check).style(Style::Tonal)).clicked() || out.submitted;
                    let skip = ui.add(Button::new(tr("overlay_skip")).style(Style::Text)).clicked();
                    if save || skip {
                        let note = (save && !self.note.trim().is_empty()).then(|| self.note.trim().to_owned());
                        c.run(move |s| app::set_block_note(s, block, note));
                    }
                });
            });
            ui.add_space(12.0);
        } else {
            self.note_for = None;
        }
        self.plan_card(ui, c, v);
    }

    fn plan_card(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, v: &View) {
        let s = Theme::get(ui.ctx()).scheme;
        widgets::surface(ui, s.surface_container_low, |ui| {
            ui.horizontal(|ui| {
                widgets::heading(ui, tr("main_day_plan"));
                // Today's kind: a lighter one only outside the lock.
                let chip = ui.add(Button::new(v.kind.label()).icon(Icon::ExpandMore).style(Style::Tonal).size(Size::Xs));
                let mut menu = Menu::new("cm-kind");
                for k in DayKind::ALL {
                    let lighter = rank(k) < rank(v.kind);
                    let p = c.cfg.profile(k);
                    let sub = super::plan::summary(&p.plan) + if p.block { "" } else { tr("log_no_lock") };
                    menu = menu.item(MenuItem::new(format!("{} · {}", k.label(), sub)).selected(k == v.kind).enabled(!lighter || v.can.lighter_kind));
                }
                if let Some(i) = menu.attach(&chip) {
                    let kind = DayKind::ALL[i];
                    if kind != v.kind {
                        c.run_say(move |s| {
                            app::set_day_kind(s, kind)?;
                            Ok(tr!("today_today_is_a_day", kind = kind.label().to_lowercase()))
                        });
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(Button::new(tr("today_edit")).style(Style::Text).size(Size::Xs)).clicked() {
                        *c.navigate = Some(Route::Plan);
                    }
                    if ui.add(Button::new(tr("app_mini_timer")).icon(Icon::Pip).style(Style::Text).size(Size::Xs)).clicked() {
                        c.bridge.ask_toggle_mini();
                    }
                });
            });
            if !v.blocks.is_empty() {
                widgets::muted(ui, &tr!("today_of_of_study", work_ms = dur(v.work_ms), planned_ms = dur(v.planned_ms)));
                widgets::bar(ui, if v.planned_ms > 0 { v.work_ms as f32 / v.planned_ms as f32 } else { 0.0 }, 6.0);
            }
            ui.add_space(8.0);
            // Today's day end, and whether the rest of the plan fits before it.
            ui.horizontal(|ui| {
                ui.add(Icon::Alarm.widget(false, s.on_surface_variant, 20.0));
                let mut t = format!("{} {}", tr("dialog_day_end"), end_label(v));
                if v.day_end_changed {
                    t += &format!(" · {} {}", tr("today_usually"), v.day_end_base);
                }
                ui.label(TypeRole::BodyMedium.style().rich(t, s.on_surface));
                if v.can.set_day_end {
                    let b = ui.add(Button::new(tr("today_change")).style(Style::Text).size(Size::Xs));
                    self.day_end_menu(&b, c, v);
                }
            });
            let f = &v.forecast;
            if v.mode == clockmanage_core::day::Mode::Plan && !v.completed && f.work_left_ms > 0 && !v.after_day_end {
                let (t, col) = if f.fits { (tr!("today_the_plan_fits_to_spare", margin_ms = dur(f.margin_ms)), s.primary) } else { (tr!("today_the_plan_is_too_long", f = dur(-f.margin_ms)), s.error) };
                ui.label(TypeRole::BodyMedium.style().rich(t, col));
            }
            ui.add_space(8.0);
            if v.blocks.is_empty() {
                widgets::muted(ui, tr("today_todays_plan_is_empty"));
                if ui.add(Button::new(tr("today_make_a_plan")).icon(Icon::Add).style(Style::Tonal)).clicked() {
                    *c.navigate = Some(Route::Plan);
                }
            }
            for b in &v.blocks {
                let brk = b.kind == clockmanage_core::day::ItemKind::Break;
                let fill = if b.current { s.secondary_container } else { Color32::TRANSPARENT };
                egui::Frame::new().fill(fill).corner_radius(egui::CornerRadius::same(16)).inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let icon = if b.done { Icon::Check } else if brk { Icon::Coffee } else { Icon::Schedule };
                        ui.add(icon.widget(b.done, if b.done { s.primary } else { s.on_surface_variant }, 20.0));
                        ui.label(TypeRole::TitleSmall.style().rich(&b.name, if b.done { s.on_surface_variant } else { s.on_surface }));
                        let meta = if brk {
                            let st = if b.done { if b.started { tr("plan_done") } else { tr("today_skipped") } } else if b.started { tr("stats_running") } else if b.queued { tr("today_queued") } else { tr("today_segment") };
                            format!("{} {} · {}", b.minutes, tr("overlay_min"), st)
                        } else {
                            let st = if b.done { tr("today_done").to_string() } else { format!("{} {}/{}", tr("today_part"), (b.parts_done + 1).min(b.parts), b.parts) };
                            format!("{} {} {} {} · {}", b.work_ms / MIN, tr("dialog_of"), b.minutes, tr("overlay_min"), st)
                        };
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(TypeRole::BodySmall.style().rich(meta, s.on_surface_variant));
                        });
                    });
                    if !brk && !b.done {
                        widgets::bar(ui, b.work_ms as f32 / (f64::from(b.minutes) * 60_000.0) as f32, 4.0);
                    }
                });
            }
        });
    }

    /// "+30 min / +1 h / +2 h" for today's day end, or another time.
    fn day_end_menu(&mut self, anchor: &egui::Response, c: &mut Ctx<'_>, v: &View) {
        const MAX: u32 = 26 * 60;
        let mut opts: Vec<u32> = vec![];
        if v.can.extend_day_end {
            let base = v.day_end_min.max(v.now_min);
            for add in [30, 60, 120] {
                let m = (base + add).div_ceil(5) * 5;
                if m <= MAX && m > v.day_end_min && !opts.contains(&m) {
                    opts.push(m);
                }
            }
        }
        let label = |m: u32| format!("{} {:02}:{:02}{}", tr("today_until"), m / 60 % 24, m % 60, if m >= 1440 { tr("settings_night") } else { "" });
        let mut menu = Menu::new("cm-dayend");
        for &m in &opts {
            menu = menu.item(MenuItem::new(label(m)).icon(Icon::Schedule));
        }
        menu = menu.item(MenuItem::new(tr("today_other_time")).icon(Icon::Edit));
        if let Some(i) = menu.attach(anchor) {
            if let Some(&m) = opts.get(i) {
                let minutes = m;
                let text = tr!("today_studying_today_until", choice = format!("{:02}:{:02}", m / 60 % 24, m % 60));
                c.run_say(move |s| {
                    app::extend_day_end(s, minutes)?;
                    Ok(text)
                });
            } else {
                self.day_end.open(&v.day_end);
            }
        }
    }

    /// Closing a block early, on the minutes worked: press and hold.
    fn finish_dialog(&mut self, ctx: &egui::Context, c: &mut Ctx<'_>, v: &View) {
        if !self.finish_open {
            return;
        }
        let Some(i) = v.phase.block.or(v.blocks.iter().position(|b| b.current)) else {
            self.finish_open = false;
            return;
        };
        let Some(b) = v.blocks.get(i) else { return };
        // Whole minutes, rounded down: the backend closes on exactly this.
        let to = (b.work_ms / MIN).max(1);
        let cut = i64::from(b.minutes) - to;
        let name = b.name.clone();
        let mut text = format!(
            "{} {} {} {} {}. {}",
            tr("dialog_worked"),
            crate::widgets::dec(b.work_ms as f64 / MIN as f64, 1),
            tr("dialog_of"),
            b.minutes,
            tr("overlay_min"),
            tr!("dialog_the_blocks_plan_becomes_min", to = to)
        );
        if cut > 0 {
            text += &format!(" — {cut} {} {}", tr("overlay_min"), tr("dialog_not_worked_leave_the_plan"));
        }
        text += &format!(". {}", tr("dialog_this_goes_to_the_log"));
        let mut open = true;
        let mut done = false;
        let out = nikgob_md3e::components::Dialog::new("cm-finish", format!("{}{}{}", tr("dialog_close"), name, tr("dialog_now")))
            .icon(Icon::Check)
            .supporting(text)
            .action(tr("dialog_no_keep_working"))
            .show_with(ctx, &mut open, |ui| {
                done = widgets::hold_button(ui, "finish", tr("dialog_hold_3_s_close"), 3.0, true);
            });
        if done {
            let n = name.clone();
            c.run_say(move |s| {
                app::finish_block(s, Some(n.clone()))?;
                Ok(tr!("app_closed", block_name = n))
            });
            open = false;
        }
        if out.action.is_some() || out.dismissed {
            open = false;
        }
        self.finish_open = open;
    }

    /// A start at night takes a hold, so one stray click doesn't start the day.
    fn night_dialog(&mut self, ctx: &egui::Context, c: &mut Ctx<'_>, v: &View) {
        if !self.night_open {
            return;
        }
        let mut open = true;
        let mut done = false;
        let sec = v.night_hold_sec.max(1);
        let out = nikgob_md3e::components::Dialog::new("cm-night", tr("dialog_start_the_day_at_night"))
            .icon(Icon::Bedtime)
            .supporting(tr("dialog_its_night_now_the_study"))
            .action(tr("ui_cancel"))
            .show_with(ctx, &mut open, |ui| {
                done = widgets::hold_button(ui, "night", &tr!("dialog_hold_s_start", s = sec), sec as f32, true);
            });
        if done {
            c.run(|s| app::start_day(s, Some(true)));
            open = false;
        }
        if out.action.is_some() || out.dismissed {
            open = false;
        }
        self.night_open = open;
    }
}

fn rank(k: DayKind) -> u8 {
    match k {
        DayKind::Off => 0,
        DayKind::Light => 1,
        DayKind::Full => 2,
    }
}

pub fn end_label(v: &View) -> String {
    format!("{}{}", v.day_end, if v.day_end_next_day { tr("settings_night") } else { "" })
}

/// (fraction of the ring, the wave moves, the big text, the line over it).
fn dial(v: &View) -> (f32, bool, String, String) {
    let p = &v.phase;
    match p.kind.as_str() {
        "work" | "break" | "lunch_break" => {
            let frac = if p.dur_ms > 0 { p.elapsed_ms as f32 / p.dur_ms as f32 } else { 0.0 };
            let state = if p.paused { tr("today_paused") } else if p.kind == "work" { tr("log_work") } else { tr("log_break") };
            (frac, p.running, mmss(p.remaining_ms), state.into())
        }
        "segment" => {
            let over = p.remaining_ms < 0;
            if p.stopwatch {
                let frac = if p.dur_ms > 0 { (p.elapsed_ms as f32 / p.dur_ms as f32).min(1.0) } else { 0.0 };
                let state = if over { tr("today_untimed_longer_than_usual") } else { tr("mini_untimed") };
                return (frac, true, mmss(p.elapsed_ms), state.into());
            }
            let frac = if over { 1.0 } else { p.elapsed_ms as f32 / p.dur_ms.max(1) as f32 };
            let big = if over { format!("+{}", mmss(-p.remaining_ms)) } else { mmss(p.remaining_ms) };
            let state = if p.prep {
                if over { tr("mini_time_to_lie_down") } else { tr("mini_getting_ready") }
            } else if over {
                tr("mini_over")
            } else if p.alarm {
                tr("today_nap_alarm")
            } else {
                tr("today_segment")
            };
            (frac, !over, big, state.into())
        }
        "await" => (0.0, false, mmss(p.waiting_ms), tr("android_main_waiting_for_you").into()),
        "lunch" => (0.0, false, mmss(p.elapsed_ms), tr("log_lunch").into()),
        "done" => (1.0, false, "✓".into(), tr("today_done").into()),
        _ => {
            let big = if v.planned_ms > 0 { dur(v.planned_ms) } else { "—".into() };
            let state = if v.mode == clockmanage_core::day::Mode::Single { "" } else { tr("today_planned") };
            (0.0, false, big, state.into())
        }
    }
}

/// The phase's title and the line under it.
fn titles(v: &View) -> (String, String) {
    let p = &v.phase;
    match p.kind.as_str() {
        "await" => (p.title.clone(), p.subtitle.clone()),
        "done" => (p.title.clone(), tr!("today_of_study", work_ms = dur(v.work_ms))),
        "idle" => {
            let title = if v.started {
                p.title.clone()
            } else if v.study_day {
                tr("today_ready_to_start").into()
            } else if v.time_off.is_some() && v.kind == DayKind::Off {
                tr("settings_time_off").into()
            } else {
                tr("config_day_off").into()
            };
            let sub = if v.started {
                String::new()
            } else if v.blocks.is_empty() {
                tr("today_add_blocks_to_the_plan").into()
            } else {
                let names = v.blocks.iter().filter(|b| b.kind != clockmanage_core::day::ItemKind::Break).map(|b| b.name.clone()).collect::<Vec<_>>().join(" · ");
                format!("{} · {}", tr!("today_planned_of_study", planned_ms = dur(v.planned_ms)), names)
            };
            (title, sub)
        }
        _ => (p.title.clone(), p.subtitle.clone()),
    }
}

type Control = (Act, String, Icon, Style, Size);

/// The presses the phase offers, the main one first.
fn controls(v: &View) -> Vec<Control> {
    let p = &v.phase;
    let c = &v.can;
    let mut out: Vec<Control> = vec![];
    let mut b = |a: Act, label: String, icon: Icon, style: Style, size: Size| out.push((a, label, icon, style, size));
    match p.kind.as_str() {
        "idle" => {
            if c.start_day {
                if c.night_start {
                    b(Act::Night, tr("app_start_day").into(), Icon::Bedtime, Style::Filled, Size::M);
                } else {
                    b(Act::StartDay, tr("app_start_day").into(), Icon::Play, Style::Filled, Size::M);
                }
            }
        }
        "work" => {
            if c.resume {
                b(Act::Resume, tr("app_resume").into(), Icon::Play, Style::Filled, Size::M);
            } else if c.pause {
                b(Act::Pause, tr("day_pause").into(), Icon::Pause, Style::Filled, Size::M);
            }
            if c.undo_skip {
                b(Act::Undo, tr("today_bring_the_break_back").into(), Icon::Refresh, Style::Tonal, Size::S);
            }
            if c.segment {
                b(Act::Segment, tr("today_segment_after_this_part").into(), Icon::Add, Style::Text, Size::S);
            }
        }
        "break" => {
            if c.resume {
                b(Act::Resume, tr("today_resume_the_break").into(), Icon::Play, Style::Filled, Size::S);
            } else if c.pause {
                b(Act::Pause, tr("day_pause").into(), Icon::Pause, Style::Tonal, Size::S);
            }
            b(Act::StartNext, tr("today_start_now").into(), Icon::Skip, if c.resume { Style::Tonal } else { Style::Filled }, Size::S);
            if c.segment {
                b(Act::Segment, tr("config_segment").into(), Icon::Coffee, Style::Outlined, Size::S);
            }
        }
        "lunch_break" => b(Act::StartNext, tr("today_end_lunch_early").into(), Icon::Skip, Style::Tonal, Size::S),
        "await" => {
            b(Act::StartNext, start_label(p), Icon::Play, Style::Filled, Size::M);
            if c.extend_ended {
                b(Act::Extend, tr!("today_plus_min", min = 10), Icon::Add, Style::Tonal, Size::S);
            }
            if c.segment {
                b(Act::Segment, tr("config_segment").into(), Icon::Coffee, Style::Tonal, Size::S);
            }
        }
        "segment" => {
            if c.lay_down {
                b(Act::LayDown, tr("app_in_bed").into(), Icon::Bed, Style::Filled, Size::M);
                b(Act::EndSegment, if p.alarm { tr("today_skip_the_nap") } else { tr("today_cancel") }.into(), Icon::Close, Style::Text, Size::S);
            } else if c.back_start && !p.alarm {
                b(Act::BackStart, tr("today_back_start").into(), Icon::Play, Style::Filled, Size::M);
                b(Act::EndSegment, tr!("mini_done_with", p = p.title.to_lowercase()), Icon::Check, Style::Text, Size::S);
            } else {
                let label = if p.alarm { tr("app_im_up").to_string() } else { tr!("mini_done_with", p = p.title.to_lowercase()) };
                b(Act::EndSegment, label, if p.alarm { Icon::Alarm } else { Icon::Check }, Style::Filled, Size::M);
            }
            if c.segment_minutes && p.minutes > 5 {
                b(Act::Less, tr!("today_minus_min", min = 5), Icon::Remove, Style::Outlined, Size::S);
            }
            if c.segment_minutes && p.minutes < p.max_min {
                b(Act::More, tr!("today_plus_min", min = 10), Icon::Add, Style::Outlined, Size::S);
            }
            if c.segment {
                b(Act::Segment, tr("dialog_queue").into(), Icon::Add, Style::Outlined, Size::S);
            }
            if c.segment_mode {
                b(Act::Mode, if p.stopwatch { tr("dialog_timed") } else { tr("dialog_untimed") }.into(), if p.stopwatch { Icon::Schedule } else { Icon::Timer }, Style::Text, Size::S);
            }
        }
        "lunch" => b(Act::StartNext, tr("mini_done_eating_start").into(), Icon::Play, Style::Filled, Size::M),
        _ => {}
    }
    if c.finish_block {
        b(Act::Finish, tr("today_close_block").into(), Icon::Check, Style::Text, Size::S);
    }
    if c.stop_single {
        b(Act::StopSingle, tr("today_stop").into(), Icon::Stop, Style::Outlined, Size::S);
    }
    out
}

/// "Start Math" for a block's first part, "Start part 2" after it.
fn start_label(p: &clockmanage_core::view::PhaseView) -> String {
    let parts: Vec<&str> = p.subtitle.split(' ').collect();
    // "Математика · часть 2 из 2" / "Math · part 2 of 2"
    let n = parts.iter().position(|w| *w == "часть" || *w == "part").and_then(|i| parts.get(i + 1)).and_then(|n| n.parse::<u32>().ok());
    match n {
        Some(1) => tr!("today_start", p = p.subtitle.split(" · ").next().unwrap_or_default()),
        Some(m) => tr!("today_start_part", m = m),
        None => tr("overlay_start").into(),
    }
}
