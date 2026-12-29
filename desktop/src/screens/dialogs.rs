//! Modal dialogs several screens open: the segment picker, emergency access, the day end, the
//! single timer. Laid out as the web UI's: a headline, the text, the fields, and the actions at
//! the bottom right — the main one filled, with its icon.

use clockmanage_backend::app::{self, SegmentPick};
use clockmanage_core::clock::{self, MIN};
use clockmanage_core::config::SegmentType;
use clockmanage_core::day::SingleCfg;
use clockmanage_core::i18n::tr;
use clockmanage_core::tr;
use clockmanage_core::view::View;
use egui::text::LayoutJob;
use egui::{Color32, Context, Event, Id, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use nikgob_md3e::components::{Dialog, IconButton, InputChip, Size, Switch, TextField};
use nikgob_md3e::{ColorScheme, Icon, Theme, TypeRole, TypeStyle};

use super::segmented::{segmented, Part};
use super::today::btn::{self, Big, Look, Spec};
use crate::app::Ctx;
use crate::widgets::{self, dur};

/// A paragraph laid out from `job`, wrapped to the width.
fn para(ui: &mut Ui, mut job: LayoutJob) {
    job.wrap.max_width = ui.available_width();
    // Glyphs in the middle of each row's line box.
    let shift = job.sections.first().map_or(0.0, |s| nikgob_md3e::typography::para_shift(ui.ctx(), &s.format));
    let g = ui.painter().layout_job(job);
    let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
    ui.painter().galley(r.min + Vec2::new(0.0, shift), g, Color32::PLACEHOLDER);
}

/// Plain text in a role and a colour, wrapped.
fn text(ui: &mut Ui, role: TypeRole, t: &str, color: Color32) {
    para(ui, LayoutJob::single_section(t.to_owned(), role.style().text_format(color)));
}

/// The actions row: `(label, icon, look)`; the last one is the main one. Returns the index clicked.
pub(super) fn actions(ui: &mut Ui, id: &str, items: &[(&str, Option<Icon>, Look, bool)], danger_last: bool, grow_first: bool) -> Option<usize> {
    let s = Theme::get(ui.ctx()).scheme;
    ui.add_space(24.0);
    let n = items.len();
    let specs = items
        .iter()
        .enumerate()
        .map(|(i, (label, icon, look, enabled))| {
            let colors = if danger_last && i + 1 == n { btn::danger(&s) } else { btn::colors(*look, &s, None) };
            let mut spec = Spec::new(Id::new((id, i)), label, Big::M, *look, colors).enabled(*enabled);
            spec.icon = *icon;
            spec
        })
        .collect();
    btn::actions(ui, specs, grow_first)
}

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
/// "+" (5 minutes up to an hour, 15 past it, up to its type's limit) and until when it runs. While a segment runs the
/// picks go to its queue; during a work part they start instead of the break after it.
#[derive(Default)]
pub struct SegmentDialog {
    pub open: bool,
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
        let shown = self.open;
        let mut open = shown;
        let mut drop: Option<usize> = None;
        let mut picked: Option<usize> = None;
        let out = Dialog::new("cm-segment", headline).supporting(supporting).show_with(ctx, &mut open, |ui| {
            let s = Theme::get(ui.ctx()).scheme;
            ui.add_space(16.0);
            // What already waits behind the running segment: each can be taken out.
            if !v.phase.queue.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                    ui.label(TypeRole::BodyMedium.style().rich(tr("dialog_already_queued"), s.on_surface_variant));
                    for (i, q) in v.phase.queue.iter().enumerate() {
                        if InputChip::new(q.clone()).removable(true).id_salt(("q", i)).show(ui).removed {
                            drop = Some(i);
                        }
                    }
                });
                ui.add_space(16.0);
            }
            // How it counts: down from its length, or up without an end.
            let modes = [Part::new(tr("dialog_timed")).icon(Icon::Schedule), Part::new(tr("dialog_untimed")).icon(Icon::Timer)];
            if let Some(sw) = segmented(ui, Id::new("cm-seg-mode"), &modes, usize::from(self.stopwatch)) {
                self.stopwatch = sw == 1;
            }
            ui.add_space(16.0);
            // The types: lunch, a nap, a walk…
            let specs: Vec<(String, Icon)> = types
                .iter()
                .map(|t| {
                    let lunch = t.name.to_lowercase().starts_with(&tr("config_lunch").to_lowercase());
                    let icon = if t.alarm { Icon::Alarm } else if lunch || t.open_access { Icon::Restaurant } else { Icon::Coffee };
                    (tr!("dialog_type_minutes", name = t.name, minutes = t.minutes), icon)
                })
                .collect();
            picked = wrap_buttons(ui, "cm-seg-type", &specs, Look::Tonal, &s);
            ui.add_space(16.0);
            // The picks, one after another, until when each runs.
            if self.picks.is_empty() {
                text(ui, TypeRole::BodyMedium, if self.stopwatch { tr("dialog_a_stopwatch_counting_up_no_end") } else { tr("dialog_tap_a_type_several_are_fine") }, s.on_surface_variant);
            }
            let mut at = start_at;
            let mut remove = None;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                let n = self.picks.len();
                for (i, p) in self.picks.iter_mut().enumerate() {
                    at += i64::from(if p.stopwatch { 0 } else { p.prep } + p.minutes) * MIN;
                    let label = if p.stopwatch {
                        format!("{} {}", p.name, tr("mini_untimed"))
                    } else {
                        let prep = if p.prep > 0 { tr!("dialog_to_get_ready", prep_min = p.prep) } else { String::new() };
                        format!("{} {} {}{prep}", p.name, p.minutes, tr("overlay_min"))
                    };
                    let until = tr!("dialog_until", time = widgets::hm(at, tz));
                    // A chip that doesn't fit the rest of the row starts the next one.
                    let width = |t: &str, st: TypeStyle| ui.painter().layout_job(st.job(t.to_owned(), Color32::WHITE)).size().x;
                    let mut w = 12.0 + width(&label, TypeStyle::new(14.0, 20.0, 500, 0.1)) + 6.0 + 48.0 + 4.0;
                    if !p.stopwatch {
                        w += width(&until, TypeRole::BodySmall.style()) + 6.0 + 2.0 * (48.0 + 6.0);
                    }
                    if i > 0 && ui.available_rect_before_wrap().width() < w + 8.0 {
                        ui.end_row();
                    }
                    let r = egui::Frame::new()
                        .stroke(Stroke::new(1.0, s.outline_variant))
                        .corner_radius(egui::CornerRadius::same(8))
                        .inner_margin(egui::Margin { left: 12, right: 4, top: 2, bottom: 2 })
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                ui.label(TypeStyle::new(14.0, 20.0, 500, 0.1).rich(&label, s.on_surface));
                                if !p.stopwatch {
                                    ui.label(TypeRole::BodySmall.style().rich(&until, s.on_surface_variant));
                                    let less = ui.add(IconButton::new(Icon::Remove).size(Size::Xs).enabled(p.minutes > 5).tooltip(tr!("today_minus_min", min = step(p.minutes, false))).id_salt(("less", i)));
                                    let more = ui.add(IconButton::new(Icon::Add).size(Size::Xs).enabled(p.minutes < p.max).tooltip(tr!("today_plus_min", min = step(p.minutes, true))).id_salt(("more", i)));
                                    if less.clicked() && p.minutes > 5 {
                                        let k = step(p.minutes, false);
                                        p.minutes = (p.minutes.div_ceil(k) * k).saturating_sub(k).max(5);
                                    }
                                    if more.clicked() && p.minutes < p.max {
                                        let k = step(p.minutes, true);
                                        p.minutes = (p.minutes / k * k + k).min(p.max);
                                    }
                                }
                                if ui.add(IconButton::new(Icon::Close).size(Size::Xs).tooltip(tr("blocking_remove")).id_salt(("rm", i))).clicked() {
                                    remove = Some(i);
                                }
                            });
                        });
                    let _ = r;
                    if i + 1 < n {
                        ui.label(TypeRole::BodyLarge.style().rich("→", s.on_surface_variant));
                    }
                }
            });
            if let Some(i) = remove {
                self.picks.remove(i);
            }
            let acts = [(tr("ui_cancel"), None, Look::Text, true), (ok_label, Some(Icon::Play), Look::Filled, !self.picks.is_empty())];
            match actions(ui, "cm-seg-act", &acts, false, false) {
                Some(0) => self.open = false,
                Some(_) if !self.picks.is_empty() => {
                    let items: Vec<SegmentPick> = self.picks.iter().map(|p| SegmentPick { name: p.name.clone(), minutes: Some(p.minutes), stopwatch: p.stopwatch }).collect();
                    let names = self.picks.iter().map(|p| p.name.clone()).collect::<Vec<_>>().join(" → ");
                    let queued = running || work;
                    c.run_say(move |s| {
                        app::start_segments(s, items)?;
                        Ok(names + if queued { tr("today_suffix_queued") } else { tr("today_countdown_started") })
                    });
                    self.open = false;
                }
                _ => {}
            }
        });
        if !shown {
            return;
        }
        if let Some(i) = picked.and_then(|i| types.get(i)) {
            let prep = if self.stopwatch { 0 } else { i.prep() };
            self.picks.push(Pick { name: i.name.clone(), minutes: i.minutes, max: i.max().max(i.minutes), prep, stopwatch: self.stopwatch });
        }
        if let Some(i) = drop {
            c.run_say(move |s| app::drop_queued(s, i).map(|()| tr("dialog_removed_from_the_queue").to_owned()));
        }
        if out.dismissed || !self.open {
            open = false;
        }
        self.open = open;
        if !self.open {
            ctx.request_repaint();
        }
    }
}

/// The segment dialog's "−" / "+" (`up`) from `minutes`: 5 minutes up to an hour, 15 past it,
/// so a long walk is a few presses away.
fn step(minutes: u32, up: bool) -> u32 {
    if (up && minutes >= 60) || (!up && minutes > 60) { 15 } else { 5 }
}

/// Buttons that wrap into rows, 8 apart. Returns the index clicked.
fn wrap_buttons(ui: &mut Ui, id: &str, items: &[(String, Icon)], look: Look, s: &ColorScheme) -> Option<usize> {
    let width = ui.available_width();
    let ws: Vec<f32> = items.iter().map(|(l, _)| btn::width(ui, l, true, Big::M, look)).collect();
    let mut rows: Vec<Vec<usize>> = vec![];
    let mut rw = 0.0;
    for (i, w) in ws.iter().enumerate() {
        match rows.last_mut() {
            Some(r) if rw + 8.0 + w <= width => {
                r.push(i);
                rw += 8.0 + w;
            }
            _ => {
                rows.push(vec![i]);
                rw = *w;
            }
        }
    }
    let h = rows.len() as f32 * 48.0 - 8.0;
    let (area, _) = ui.allocate_exact_size(Vec2::new(width, h.max(0.0)), Sense::hover());
    let mut clicked = None;
    for (ri, row) in rows.iter().enumerate() {
        let mut x = area.left();
        for &i in row {
            let r = Rect::from_min_size(Pos2::new(x, area.top() + ri as f32 * 48.0), Vec2::new(ws[i], 40.0));
            if btn::paint(ui, r, Spec::new(Id::new((id, i)), &items[i].0, Big::M, look, btn::colors(look, s, None)).icon(items[i].1)).clicked() {
                clicked = Some(i);
            }
            x += ws[i] + 8.0;
        }
    }
    clicked
}

/// Emergency access: the long phrase from the settings, typed by hand, opens everything for a
/// few minutes.
#[derive(Default)]
pub struct EmergencyDialog {
    pub open: bool,
    phrase: String,
    /// The phrase field takes the focus once, when the dialog opens.
    focus: bool,
}

impl EmergencyDialog {
    pub fn open(&mut self) {
        self.open = true;
        self.phrase.clear();
        self.focus = true;
    }

    pub fn show(&mut self, ctx: &Context, c: &Ctx<'_>) {
        let cfg = c.cfg;
        let count = c.snap.view.emergency_count;
        let target: Vec<char> = norm(&cfg.emergency_phrase).chars().collect();
        // No shortcuts: pasting is off while the dialog is up.
        if self.open {
            let pasted = ctx.input_mut(|i| {
                let before = i.events.len();
                i.events.retain(|e| !matches!(e, Event::Paste(_)));
                before != i.events.len()
            });
            if pasted {
                c.say(tr("dialog_pasting_is_off_type_it_by"));
            }
        }
        let typed: Vec<char> = norm(&self.phrase).chars().collect();
        let same = typed.iter().zip(&target).take_while(|(a, b)| a == b).count();
        let ok = typed == target;
        let shown = self.open;
        let mut open = shown;
        let out = Dialog::new("cm-emergency", tr("blocking_emergency_access")).show_with(ctx, &mut open, |ui| {
            let s = Theme::get(ui.ctx()).scheme;
            ui.add_space(16.0);
            let body = TypeRole::BodyMedium.style();
            let mut job = LayoutJob::default();
            job.append(&format!("{} ", tr("dialog_opens_everything_blocked_for")), 0.0, body.text_format(s.on_surface));
            job.append(&format!("{} {}", cfg.emergency_min, tr("blocking_minutes")), 0.0, body.with_weight(600).text_format(s.on_surface));
            let mut tail = tr("dialog_then_the_lock_comes_back_by").to_owned();
            if count > 0 {
                tail += &tr!("dialog_time_s_today_already", count_today = count);
            }
            job.append(&format!("{tail}."), 0.0, body.text_format(s.on_surface));
            para(ui, job);
            ui.add_space(16.0);
            text(ui, TypeRole::LabelMedium, tr("dialog_type_the_phrase_by_hand_character"), s.on_surface_variant);
            ui.add_space(8.0);
            // The phrase to copy, by eye.
            egui::Frame::new().fill(s.surface_container_highest).corner_radius(egui::CornerRadius::same(12)).inner_margin(egui::Margin::symmetric(16, 12)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                text(ui, TypeRole::BodyLarge, &cfg.emergency_phrase, s.on_surface);
            });
            ui.add_space(16.0);
            let mut count_line = format!("{same} {} {}", tr("dialog_of"), target.len());
            let wrong = same < typed.len();
            if wrong {
                count_line += &format!("{}{}", tr("dialog_mistake_at_character"), same + 1);
            }
            // Three lines, as the web UI's textarea: the label over it, the count under it.
            let tone = if wrong { s.error } else { s.on_surface_variant };
            ui.label(TypeRole::LabelMedium.emphasized().rich(tr("dialog_phrase"), tone));
            ui.add_space(4.0);
            let id = Id::new("cm-emergency-phrase");
            if shown {
                focus_once(ui, id, &mut self.focus);
            }
            phrase_field(ui, id, &mut self.phrase, wrong);
            ui.add_space(4.0);
            ui.label(TypeRole::LabelMedium.emphasized().rich(count_line, tone));
            let open_for = format!("{} {} {}", tr("dialog_open_for"), cfg.emergency_min, tr("overlay_min"));
            let acts = [(tr("dialog_never_mind_back_to_work"), None, Look::Text, true), (open_for.as_str(), Some(Icon::LockOpen), Look::Filled, ok)];
            match actions(ui, "cm-emergency-act", &acts, true, false) {
                Some(0) => self.open = false,
                Some(_) if ok => {
                    let phrase = self.phrase.clone();
                    c.run(move |s| app::emergency(s, phrase).map(|_| ()));
                    self.open = false;
                }
                _ => {}
            }
        });
        if !shown {
            self.focus = false;
            return;
        }
        if out.dismissed || !self.open {
            open = false;
        }
        self.open = open;
        if !self.open {
            ctx.request_repaint();
        }
    }
}

/// The phrase as compared: spaces don't matter (as in the backend).
fn norm(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Gives `id` the focus until it has it, then lets go (`pending` clears), so the other fields
/// and the buttons can be clicked and tabbed to after the dialog opened.
pub(crate) fn focus_once(ui: &Ui, id: Id, pending: &mut bool) {
    if !*pending {
        return;
    }
    if ui.memory(|m| m.has_focus(id)) {
        *pending = false;
    } else {
        ui.memory_mut(|m| m.request_focus(id));
    }
}

/// The phrase typed by hand: an outlined field of three lines (the web's `textarea rows="3"`),
/// red on a mistake.
pub(crate) fn phrase_field(ui: &mut Ui, id: Id, buf: &mut String, mistake: bool) {
    let s = Theme::get(ui.ctx()).scheme;
    let focused = ui.memory(|m| m.has_focus(id));
    let w = if focused { 2.0 } else { 1.0 };
    let color = if mistake {
        s.error
    } else if focused {
        s.primary
    } else {
        s.outline
    };
    // One widget, padding and all: a click anywhere in the box goes to the text.
    let r = ui.add(
        egui::TextEdit::multiline(buf)
            .id(id)
            .frame(egui::Frame::NONE)
            .margin(egui::Margin::symmetric(14, 10))
            .font(TypeRole::BodyLarge.font_id())
            .text_color(s.on_surface)
            .desired_rows(3)
            .desired_width(f32::INFINITY),
    );
    ui.painter().rect_stroke(r.rect, egui::CornerRadius::same(4), Stroke::new(w, color), egui::StrokeKind::Inside);
}

/// A one-off day end for today, later when there is no time or earlier to finish sooner: the
/// time, a reason for the log, and whether the rest of the plan fits before it.
#[derive(Default)]
pub struct DayEndDialog {
    pub open: bool,
    time: String,
    reason: String,
    /// The time field takes the focus once, when the dialog opens.
    focus: bool,
}

impl DayEndDialog {
    pub fn open(&mut self, v: &View) {
        self.open = true;
        self.time = v.day_end.clone();
        self.reason.clear();
        self.focus = true;
    }

    pub fn show(&mut self, ctx: &Context, c: &Ctx<'_>) {
        let v = &c.snap.view;
        // Minutes after the day's midnight; up to 02:00 counts as the night after.
        let midnight = v.day_end_at - i64::from(v.day_end_min) * MIN;
        let target = clock::parse_hm(self.time.trim()).map(|m| midnight + i64::from(if m <= 120 { m + 1440 } else { m }) * MIN);
        let f = &v.forecast;
        let (fit, bad) = match target {
            None => (tr("dialog_enter_a_time").to_owned(), true),
            Some(ts) if ts <= v.now => (tr("dialog_that_time_has_passed").to_owned(), true),
            Some(_) if f.work_left_ms <= 0 => (tr("dialog_todays_plan_is_already_closed").to_owned(), false),
            Some(ts) => {
                let margin = ts - f.finish_at;
                let fit = if margin >= 0 { tr!("dialog_fits_spare", spare = dur(margin)) } else { tr!("dialog_too_long", over = dur(-margin)) };
                (tr!("dialog_left_of_study_of_breaks", work_left_ms = dur(f.work_left_ms), breaks_left_ms = dur(f.breaks_left_ms), fit = fit), false)
            }
        };
        let shown = self.open;
        let mut open = shown;
        let supporting = format!("{} {}{}", tr("dialog_today_only_the_setting_stays"), v.day_end_base, tr("dialog_the_lock_the_timers_and_the"));
        let mut submit: Option<String> = None;
        let out = Dialog::new("cm-dayend", tr("dialog_day_end")).supporting(supporting).show_with(ctx, &mut open, |ui| {
            let s = Theme::get(ui.ctx()).scheme;
            ui.add_space(16.0);
            let half = ((ui.available_width() - 16.0) * 0.5).max(160.0);
            let focus = shown && std::mem::take(&mut self.focus);
            let out = TextField::new(&mut self.time, tr("dialog_day_end_field")).outlined().placeholder("23:00").supporting(tr("dialog_later_than_now_and_no_later")).width(half.min(ui.available_width())).request_focus(focus).id_salt("cm-dayend-time").show(ui);
            ui.add_space(12.0);
            // Enter in the reason saves too, as in the time field.
            let why = TextField::new(&mut self.reason, tr("dialog_reason_for_the_log_optional")).outlined().id_salt("cm-dayend-reason").show(ui);
            let entered = out.submitted || why.submitted;
            ui.add_space(12.0);
            text(ui, TypeRole::BodyMedium, &fit, if bad { s.error } else { s.on_surface });
            let back = format!("{} {}", tr("dialog_back_to"), v.day_end_base);
            let mut acts: Vec<(&str, Option<Icon>, Look, bool)> = vec![];
            if v.day_end_changed {
                acts.push((&back, None, Look::Text, true));
            }
            acts.push((tr("ui_cancel"), None, Look::Text, true));
            acts.push((tr("overlay_save"), Some(Icon::Check), Look::Filled, !bad));
            let n = acts.len();
            match actions(ui, "cm-dayend-act", &acts, false, v.day_end_changed) {
                Some(i) if i + 1 == n => submit = Some(self.time.trim().to_owned()),
                Some(0) if v.day_end_changed => submit = Some(v.day_end_base.clone()),
                Some(_) => self.open = false,
                None if entered && !bad => submit = Some(self.time.trim().to_owned()),
                None => {}
            }
        });
        if !shown {
            self.focus = false;
            return;
        }
        if let Some(time) = submit {
            let reason = Some(self.reason.trim().to_owned()).filter(|r| !r.is_empty());
            c.run_say(move |s| {
                let r = app::set_day_end(s, time, reason)?;
                let changed = r.get("changed").and_then(serde_json::Value::as_bool).unwrap_or(true);
                if !changed {
                    return Ok(tr("today_the_day_end_didnt_change").to_owned());
                }
                let new = r.get("new").and_then(|x| x.as_str()).unwrap_or_default().to_owned();
                let night = r.get("new_is_next_day").and_then(serde_json::Value::as_bool).unwrap_or(false);
                Ok(tr!("today_todays_day_end_settings_untouched", new = new, r = if night { tr("settings_night") } else { "" }))
            });
            self.open = false;
        }
        if out.dismissed || !self.open {
            open = false;
        }
        self.open = open;
        if !self.open {
            ctx.request_repaint();
        }
    }
}

/// "Один таймер": no day plan, work and a break in rounds until stopped.
pub struct SingleDialog {
    pub open: bool,
    work: String,
    brk: String,
    has_break: bool,
    block: bool,
    /// The work field takes the focus once, when the dialog opens.
    focus: bool,
}

impl Default for SingleDialog {
    fn default() -> Self {
        Self { open: false, work: "45".into(), brk: "10".into(), has_break: true, block: true, focus: false }
    }
}

impl SingleDialog {
    pub fn open(&mut self) {
        *self = Self { open: true, focus: true, ..Self::default() };
    }

    pub fn show(&mut self, ctx: &Context, c: &Ctx<'_>) {
        let shown = self.open;
        let mut open = shown;
        let mut start = false;
        let out = Dialog::new("cm-single", tr("dialog_single_timer")).supporting(tr("dialog_no_day_plan_work_a_break")).show_with(ctx, &mut open, |ui| {
            let s = Theme::get(ui.ctx()).scheme;
            ui.add_space(16.0);
            let half = ((ui.available_width() - 16.0) * 0.5).max(120.0);
            let mut entered = false;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                let focus = shown && std::mem::take(&mut self.focus);
                let work = TextField::new(&mut self.work, tr("dialog_work_min")).outlined().width(half).request_focus(focus).id_salt("cm-single-work").show(ui);
                let brk = TextField::new(&mut self.brk, tr("dialog_break_min")).outlined().width(half).enabled(self.has_break).id_salt("cm-single-break").show(ui);
                entered = work.submitted || brk.submitted;
            });
            ui.add_space(16.0);
            toggle_line(ui, tr("dialog_break_after_work"), &mut self.has_break, "cm-single-hb", &s);
            ui.add_space(8.0);
            toggle_line(ui, tr("dialog_block_distractions"), &mut self.block, "cm-single-block", &s);
            let acts = [(tr("ui_cancel"), None, Look::Text, true), (tr("mini_start"), Some(Icon::Play), Look::Filled, true)];
            match actions(ui, "cm-single-act", &acts, false, false) {
                Some(0) => self.open = false,
                Some(_) => start = true,
                None if entered => start = true,
                None => {}
            }
        });
        if !shown {
            self.focus = false;
            return;
        }
        if start {
            match self.work.trim().parse::<u32>() {
                Ok(work) if (1..=240).contains(&work) => {
                    let break_min = if self.has_break { self.brk.trim().parse::<u32>().unwrap_or(10).clamp(1, 120) } else { 0 };
                    let cfg = SingleCfg { work_min: work, break_min, block: self.block };
                    c.run(move |s| app::start_single(s, cfg));
                    self.open = false;
                }
                _ => c.say(tr("dialog_work_is_1_to_240_minutes")),
            }
        }
        if out.dismissed || !self.open {
            open = false;
        }
        self.open = open;
        if !self.open {
            ctx.request_repaint();
        }
    }
}

/// A label with a switch at the right end.
fn toggle_line(ui: &mut Ui, label: &str, on: &mut bool, id: &str, s: &ColorScheme) {
    ui.horizontal(|ui| {
        ui.set_min_height(40.0);
        ui.label(TypeRole::BodyLarge.style().rich(label, s.on_surface));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add(Switch::new(on).label(label).id_salt(id));
        });
    });
}
