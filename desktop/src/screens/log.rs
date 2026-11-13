//! "Журнал": the list of days with each day's facts and tables (blocks, pauses, emergency
//! accesses, segments, the autolock), the week of journal hours by subject, and the export.

mod table;

use std::sync::Arc;

use clockmanage_backend::app;
use clockmanage_backend::Shared;
use clockmanage_core::chrono::{Datelike, Duration, NaiveDate};
use clockmanage_core::clock::MIN;
use clockmanage_core::config::DayKind;
use clockmanage_core::i18n::tr;
use clockmanage_core::stats::{DayStats, WeekStats};
use clockmanage_core::tr;
use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, CornerRadius, Layout, Margin, Rect, ScrollArea, Sense, Ui, Vec2};
use nikgob_md3e::components::{tooltip, Button, IconButton, InputChip, LoadingIndicator, Size, Style};
use nikgob_md3e::{with_opacity, Icon, Theme, TypeRole};

use self::table::{Cell, Table};
use super::Route;
use crate::app::{Ctx, Loader};
use crate::widgets;

/// Below this width the list and a day's details take turns.
const TWO_PANES: f32 = 760.0;
/// Today's numbers refresh this often while the log is open.
const REFRESH_MS: i64 = 30_000;

#[derive(Clone, Copy, Default, PartialEq)]
enum Mode {
    #[default]
    Days,
    Week,
}

/// One line of the list of days.
#[derive(Clone)]
struct Day {
    date: String,
    planned_min: f64,
    actual_min: f64,
    blocks_done: u64,
    blocks: u64,
    pauses: u64,
    emergencies: u64,
    kind: DayKind,
    started: bool,
}

impl Day {
    fn from_json(v: &serde_json::Value) -> Self {
        let n = |k: &str| v[k].as_u64().unwrap_or(0);
        let f = |k: &str| v[k].as_f64().unwrap_or(0.0);
        Self {
            date: v["date"].as_str().unwrap_or_default().to_owned(),
            planned_min: f("planned_min"),
            actual_min: f("actual_min"),
            blocks_done: n("blocks_done"),
            blocks: n("blocks"),
            pauses: n("pauses"),
            emergencies: n("emergencies"),
            kind: v["kind"].as_str().and_then(DayKind::from_key).unwrap_or_default(),
            started: v["started"].as_bool().unwrap_or(false),
        }
    }
}

fn load_days(s: &Arc<Shared>) -> Result<Vec<Day>, String> {
    let v = serde_json::to_value(app::list_days(s)).map_err(|e| e.to_string())?;
    Ok(v.as_array().map(|a| a.iter().map(Day::from_json).collect()).unwrap_or_default())
}

/// What of today makes its numbers worth fetching again at once.
#[derive(Clone, PartialEq)]
struct DaySig {
    date: String,
    started: bool,
    completed: bool,
    phase: String,
    block: Option<usize>,
    paused: bool,
    done: usize,
    emergencies: usize,
    kind: DayKind,
}

impl DaySig {
    fn of(v: &clockmanage_core::view::View) -> Self {
        Self {
            date: v.date.clone(),
            started: v.started,
            completed: v.completed,
            phase: v.phase.kind.clone(),
            block: v.phase.block,
            paused: v.pause.is_some(),
            done: v.blocks.iter().filter(|b| b.done).count(),
            emergencies: v.emergency_count,
            kind: v.kind,
        }
    }
}

type Week = (WeekStats, String);

#[derive(Default)]
pub struct Log {
    mode: Mode,
    days_loader: Loader<Vec<Day>>,
    days: Option<Result<Vec<Day>, String>>,
    selected: Option<String>,
    /// A narrow window shows a day's details instead of the list.
    detail_open: bool,
    detail_loader: Loader<DayStats>,
    detail_for: Option<String>,
    detail: Option<Result<DayStats, String>>,
    /// Any date of the shown week; `None`: this week.
    week_of: Option<String>,
    week_loader: Loader<Week>,
    week: Option<Result<Week, String>>,
    last_refresh: Option<i64>,
    sig: Option<DaySig>,
}

impl Log {
    pub fn entered(&mut self) {
        self.last_refresh = None;
        self.refresh();
    }

    fn refresh(&mut self) {
        self.days_loader.reload();
        self.detail_loader.reload();
        self.week_loader.reload();
    }

    pub fn show(&mut self, ui: &mut Ui, c: &mut Ctx<'_>) {
        // Today's numbers move: fetch again every 30 s and when the day itself changes.
        let v = &c.snap.view;
        let sig = DaySig::of(v);
        if self.last_refresh.is_none_or(|t| v.now - t > REFRESH_MS || v.now < t) || self.sig.as_ref() != Some(&sig) {
            if self.last_refresh.is_some() {
                self.refresh();
            }
            self.last_refresh = Some(v.now);
            self.sig = Some(sig);
        }
        self.pull(c);

        self.top_row(ui, c);
        ui.add_space(16.0);
        match self.mode {
            Mode::Days => self.days_body(ui, c),
            Mode::Week => self.week_body(ui, c),
        }
    }

    /// Take whatever finished loading.
    fn pull(&mut self, c: &Ctx<'_>) {
        if self.mode == Mode::Days {
            if let Some(r) = self.days_loader.get(c, load_days).and_then(|mut g| g.take()) {
                if let Ok(days) = &r
                    && !self.selected.as_ref().is_some_and(|s| days.iter().any(|d| &d.date == s))
                {
                    self.selected = days.first().map(|d| d.date.clone());
                }
                self.days = Some(r);
            }
            if self.detail_for != self.selected {
                self.detail_for = self.selected.clone();
                self.detail_loader = Loader::default();
            }
            if let Some(date) = self.selected.clone()
                && let Some(r) = self.detail_loader.get(c, move |s| app::day_stats(s, date)).and_then(|mut g| g.take())
            {
                self.detail = Some(r);
            }
        } else {
            let date = self.week_of.clone();
            if let Some(r) = self.week_loader.get(c, move |s| app::week(s, date.as_deref())).and_then(|mut g| g.take()) {
                self.week = Some(r);
            }
        }
    }

    /// Days | Week, and the export on the right.
    fn top_row(&mut self, ui: &mut Ui, c: &mut Ctx<'_>) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for (mode, label, tip) in [(Mode::Days, tr("log_days"), None), (Mode::Week, tr("log_week"), Some(tr("log_journal_hours_by_subject_for_the")))] {
                let sel = self.mode == mode;
                let mut b = Button::new(label).style(Style::Tonal).size(Size::S).selected(sel).id_salt(("cm-log-tab", label));
                if sel {
                    b = b.icon(Icon::Check);
                }
                let mut r = ui.add(b);
                if let Some(t) = tip {
                    r = tooltip(r, t, None);
                }
                if r.clicked() && !sel {
                    self.set_mode(mode);
                }
            }
            ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for (label, format) in [("CSV", "csv"), ("JSON", "json")] {
                    if ui.add(Button::new(label).icon(Icon::Download).style(Style::Text).size(Size::S)).clicked() {
                        c.run_say(move |s| app::export_log(s, format.to_owned()).map(|path| format!("{}: {path}", tr("log_saved"))));
                    }
                }
            });
        });
    }

    fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
        match mode {
            Mode::Week => self.week_loader.reload(),
            Mode::Days => {
                self.days_loader.reload();
                self.detail_loader.reload();
            }
        }
    }

    fn days_body(&mut self, ui: &mut Ui, c: &mut Ctx<'_>) {
        let s = Theme::get(ui.ctx()).scheme;
        let days = match &self.days {
            None => return loading(ui),
            Some(Err(e)) => {
                widgets::text(ui, TypeRole::BodyLarge, e, s.on_surface);
                return;
            }
            Some(Ok(d)) => d.clone(),
        };
        if !days.iter().any(|d| d.started || d.actual_min > 0.0) {
            empty(ui, c);
            return;
        }
        let w = ui.available_width();
        let h = ui.available_height() - 16.0;
        if w >= TWO_PANES {
            let list_w = (w * 0.36).clamp(260.0, 360.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                pane(ui, "cm-log-days", Vec2::new(list_w, h), 8, |ui| self.list(ui, &days));
                pane(ui, "cm-log-detail", Vec2::new(ui.available_width(), h), 24, |ui| self.detail(ui, false));
            });
        } else if self.detail_open {
            pane(ui, "cm-log-detail", Vec2::new(w, h), 24, |ui| self.detail(ui, true));
        } else {
            pane(ui, "cm-log-days", Vec2::new(w, h), 8, |ui| self.list(ui, &days));
        }
    }

    fn list(&mut self, ui: &mut Ui, days: &[Day]) {
        for d in days {
            let sel = self.selected.as_deref() == Some(d.date.as_str());
            if day_row(ui, d, sel).clicked() {
                self.selected = Some(d.date.clone());
                self.detail_open = true;
            }
        }
    }

    fn detail(&mut self, ui: &mut Ui, narrow: bool) {
        let s = Theme::get(ui.ctx()).scheme;
        ui.spacing_mut().item_spacing.y = 8.0;
        if narrow && ui.add(Button::new(tr("log_all_days")).icon(Icon::ArrowBack).style(Style::Text).size(Size::S)).clicked() {
            self.detail_open = false;
        }
        if self.selected.is_none() {
            widgets::text(ui, TypeRole::BodyLarge, tr("log_pick_a_day_on_the_left"), s.on_surface_variant);
            return;
        }
        match &self.detail {
            None => loading(ui),
            Some(Err(e)) => {
                widgets::text(ui, TypeRole::BodyLarge, e, s.on_surface);
            }
            Some(Ok(st)) => day_detail(ui, st),
        }
    }

    fn week_body(&mut self, ui: &mut Ui, c: &mut Ctx<'_>) {
        let s = Theme::get(ui.ctx()).scheme;
        let today = c.snap.view.date.clone();
        let week = match &self.week {
            None => return loading(ui),
            Some(Err(e)) => {
                widgets::text(ui, TypeRole::BodyLarge, e, s.on_surface);
                return;
            }
            Some(Ok(w)) => w.clone(),
        };
        let (w, tsv) = week;
        ScrollArea::vertical().id_salt("cm-log-week").auto_shrink([false, false]).show(ui, |ui| {
            widgets::surface(ui, s.surface_container_low, |ui| {
                ui.spacing_mut().item_spacing.y = 16.0;
                // ‹ 10 Nov – 16 Nov › [time off]          [Copy as a table]
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let mut shift = 0;
                    if ui.add(IconButton::new(Icon::ChevronLeft).tooltip(tr("log_previous_week"))).clicked() {
                        shift = -7;
                    }
                    let range = format!("{} – {}", short_date(w.days.first().map_or("", |d| d.as_str())), short_date(w.days.last().map_or("", |d| d.as_str())));
                    ui.label(TypeRole::TitleLarge.style().rich(range, s.on_surface));
                    if ui.add(IconButton::new(Icon::ChevronRight).tooltip(tr("log_next_week"))).clicked() {
                        shift = 7;
                    }
                    if w.time_off.iter().any(|&o| o) {
                        let _ = InputChip::new(tr("settings_time_off")).icon(Icon::Weekend).id_salt("cm-log-off").show(ui);
                    }
                    ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                        let b = Button::new(tr("log_copy_as_a_table")).icon(Icon::Copy).style(Style::Tonal).size(Size::S).enabled(!w.subjects.is_empty());
                        if ui.add(b).clicked() {
                            ui.ctx().copy_text(tsv.clone());
                            c.say(tr("log_copied_paste_it_into_a_spreadsheet"));
                        }
                    });
                    if shift != 0 {
                        let from = self.week_of.clone().unwrap_or_else(|| today.clone());
                        self.week_of = Some(shift_date(&from, shift));
                        self.week_loader = Loader::default();
                    }
                });
                if w.subjects.is_empty() {
                    let t = if w.time_off.iter().all(|&o| o) { tr("log_time_off_no_study_and_no") } else { tr("log_no_study_hours_this_week") };
                    widgets::text(ui, TypeRole::BodyLarge, t, s.on_surface_variant);
                } else {
                    week_table(ui, &w, &today);
                    let note = format!("{} {}{}", tr("log_journal_hours_every_block_is_rounded"), fmt_min(w.actual_min), tr("log_lunch_naps_and_other_segments_are"));
                    widgets::text(ui, TypeRole::BodySmall, &note, s.on_surface_variant);
                }
            });
            ui.add_space(24.0);
        });
    }
}

/// A rounded surface of a fixed size with its own scroll.
fn pane(ui: &mut Ui, id: &str, size: Vec2, margin: i8, add: impl FnOnce(&mut Ui)) {
    let s = Theme::get(ui.ctx()).scheme;
    ui.allocate_ui_with_layout(size, Layout::top_down(egui::Align::Min), |ui| {
        egui::Frame::new().fill(s.surface_container_low).corner_radius(CornerRadius::same(28)).inner_margin(Margin::same(margin)).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            ScrollArea::vertical().id_salt(id).auto_shrink([false, false]).show(ui, add);
        });
    });
}

fn loading(ui: &mut Ui) {
    ui.vertical_centered(|ui| {
        ui.add_space(32.0);
        ui.add(LoadingIndicator::new());
    });
}

/// No day with any work yet: what will be here, and the way to the timer.
fn empty(ui: &mut Ui, c: &mut Ctx<'_>) {
    let s = Theme::get(ui.ctx()).scheme;
    widgets::surface(ui, s.surface_container_low, |ui| {
        ui.vertical_centered(|ui| {
            ui.add_space(24.0);
            ui.add(Icon::History.widget(false, s.primary, 96.0));
            ui.add_space(12.0);
            ui.label(TypeRole::HeadlineSmall.style().rich(tr("log_the_log_is_empty_so_far"), s.on_surface));
            widgets::text(ui, TypeRole::BodyLarge, tr("log_the_actual_time_of_every_day"), s.on_surface_variant);
            ui.add_space(16.0);
            if ui.add(Button::new(tr("log_to_the_timer")).icon(Icon::Play).style(Style::Filled)).clicked() {
                *c.navigate = Some(Route::Today);
            }
            ui.add_space(24.0);
        });
    });
}

/// "13 November · Friday": the date and its weekday, the actual of the planned, a bar, the blocks.
fn day_row(ui: &mut Ui, d: &Day, selected: bool) -> egui::Response {
    let s = Theme::get(ui.ctx()).scheme;
    let (fg, muted) = if selected { (s.on_secondary_container, s.on_secondary_container) } else { (s.on_surface, s.on_surface_variant) };
    let width = ui.available_width();
    let pad = Vec2::new(16.0, 12.0);
    let inner = width - pad.x * 2.0;
    let painter = ui.painter().clone();
    let numbers = painter.layout_no_wrap(format!("{} / {}", fmt_min(d.actual_min), fmt_min(d.planned_min)), TypeRole::BodyMedium.font_id(), muted);
    let date = painter.layout(date_label(&d.date), TypeRole::TitleMedium.font_id(), fg, (inner - numbers.size().x - 12.0).max(40.0));
    // "3/4 blocks · light · emergency ×1 · pauses 2", the emergencies in red.
    let font = TypeRole::BodySmall.font_id();
    let mut job = LayoutJob::default();
    let add = |job: &mut LayoutJob, t: &str, color: Color32| job.append(t, 0.0, TextFormat::simple(font.clone(), color));
    add(&mut job, &format!("{}/{} {}", d.blocks_done, d.blocks, tr("log_blocks")), muted);
    if d.kind != DayKind::Full {
        add(&mut job, &format!(" · {}", d.kind.label().to_lowercase()), muted);
    }
    if d.emergencies > 0 {
        add(&mut job, " · ", muted);
        add(&mut job, &format!("{}{}", tr("log_emergency"), d.emergencies), s.error);
    }
    if d.pauses > 0 {
        add(&mut job, &format!(" · {} {}", tr("log_pauses"), d.pauses), muted);
    }
    job.wrap.max_width = inner;
    let flags = painter.layout_job(job);
    let bar_h = 4.0;
    let h = pad.y * 2.0 + date.size().y.max(numbers.size().y) + 6.0 + bar_h + 6.0 + flags.size().y;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, h), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let fill = if selected {
        s.secondary_container
    } else if resp.hovered() {
        with_opacity(s.on_surface, 0.08)
    } else {
        Color32::TRANSPARENT
    };
    painter.rect_filled(rect, CornerRadius::same(16), fill);
    let mut y = rect.top() + pad.y;
    painter.galley(egui::pos2(rect.left() + pad.x, y), date.clone(), fg);
    painter.galley(egui::pos2(rect.right() - pad.x - numbers.size().x, y + 2.0), numbers.clone(), muted);
    y += date.size().y.max(numbers.size().y) + 6.0;
    let track = Rect::from_min_size(egui::pos2(rect.left() + pad.x, y), Vec2::new(inner, bar_h));
    let frac = if d.planned_min > 0.0 { (d.actual_min / d.planned_min).min(1.0) as f32 } else { 0.0 };
    let rr = CornerRadius::same(2);
    painter.rect_filled(track, rr, with_opacity(fg, 0.14));
    if frac > 0.0 {
        painter.rect_filled(Rect::from_min_size(track.min, Vec2::new(inner * frac, bar_h)), rr, s.primary);
    }
    y += bar_h + 6.0;
    painter.galley(egui::pos2(rect.left() + pad.x, y), flags, muted);
    resp
}

/// One day: the facts, then the tables of what happened.
fn day_detail(ui: &mut Ui, st: &DayStats) {
    let s = Theme::get(ui.ctx()).scheme;
    ui.label(TypeRole::HeadlineMedium.style().rich(date_label(&st.date), s.on_surface));
    let kind = format!("{} {}{}", st.kind.label(), tr("log_day"), if st.study_day { "" } else { tr("log_no_lock") });
    widgets::muted(ui, &kind);
    ui.add_space(8.0);

    // The facts: actual of planned, pauses, access on pause (older days only), emergencies.
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(24.0, 16.0);
        fact(ui, fmt_min(st.actual_min), format!("{} {}", tr("log_actual_of"), fmt_min(f64::from(st.planned_min)).to_uppercase()), false);
        fact(ui, st.pauses_count.to_string(), format!("{} {}", tr("log_fact_pauses"), fmt_min(st.pauses_min).to_uppercase()), false);
        if st.pause_access_min > 0.0 {
            let ext = if st.pause_access_extensions > 0 { format!(" · +{}", st.pause_access_extensions) } else { String::new() };
            fact(ui, fmt_min(st.pause_access_min), format!("{}{ext}", tr("log_access_on_pause")), false);
        }
        fact(ui, st.emergency_count.to_string(), tr("log_emergency_accesses").to_owned(), st.emergency_count > 0);
    });
    ui.add_space(8.0);

    if !st.blocks.is_empty() {
        let head = vec![
            Cell::new(tr("day_block")),
            Cell::new(tr("main_plan")),
            Cell::new(tr("log_actual")),
            Cell::new(tr("log_journal")).tip(tr("log_journal_rounding_hint")),
            Cell::new(tr("log_pauses_title")),
        ];
        let mut t = Table::new("cm-log-blocks", head, &[false, true, true, true, true]);
        for b in &st.blocks {
            let mut name = Cell::new(&b.name).sub(b.note.clone());
            if b.done {
                name = name.icon(Icon::Check, s.primary);
            }
            let pauses = if b.pauses > 0 { format!("{} · {}", b.pauses, fmt_min(b.pause_min)) } else { "—".into() };
            t.row(vec![name, Cell::new(fmt_min(f64::from(b.planned_min))), Cell::new(fmt_min(b.actual_min)), Cell::new(widgets::dec(b.journal_hours, 2)), Cell::new(pauses)]);
        }
        t.foot(vec![Cell::new(tr("log_journal_total")), Cell::empty(), Cell::empty(), Cell::new(widgets::dec(st.journal_total, 2)).strong(), Cell::empty()]);
        t.show(ui);
        ui.add_space(8.0);
    }

    if !st.pauses.is_empty() {
        // Access on pause is gone since 0.5.0: its column shows up for older days only.
        let access = st.pauses.iter().any(|p| p.access_min > 0.0);
        widgets::heading(ui, tr("log_pauses_title"));
        let mut head = vec![Cell::new(tr("log_time")), Cell::new(tr("log_where")), Cell::new(tr("log_lasted"))];
        let mut right = vec![false, false, true];
        if access {
            head.push(Cell::new(tr("log_access")));
            right.push(true);
        }
        let mut t = Table::new("cm-log-pauses", head, &right);
        for p in &st.pauses {
            // A pause still running carries no end time: the stats put a word there instead.
            let end = if is_iso(&p.end) { hm_of(Some(&p.end)) } else { tr("stats_running").to_owned() };
            let during = match p.during.as_str() {
                "work" => tr("log_work").to_owned(),
                "break" => tr("log_break").to_owned(),
                "lunch" => tr("log_lunch").to_owned(),
                other => other.to_owned(),
            };
            let block = p.block.clone().filter(|b| !b.is_empty()).unwrap_or_else(|| "—".into());
            let mut row = vec![Cell::new(format!("{}–{end}", hm_of(Some(&p.start)))), Cell::new(format!("{block} · {during}")), Cell::new(fmt_min(p.minutes))];
            if access {
                let a = if p.access_min > 0.0 { format!("{}{}", fmt_min(p.access_min), if p.extensions > 0 { format!(" · +{}", p.extensions) } else { String::new() }) } else { "—".into() };
                row.push(Cell::new(a));
            }
            t.row(row);
        }
        t.show(ui);
        ui.add_space(8.0);
    }

    if !st.emergencies.is_empty() {
        widgets::heading(ui, tr("log_emergency_accesses_title"));
        let mut t = Table::new("cm-log-emergencies", vec![Cell::new(tr("log_time")), Cell::new(tr("log_duration"))], &[false, true]);
        for e in &st.emergencies {
            let lasted = format!("{}{}", fmt_min(e.minutes), if e.ended_early { tr("log_closed_early") } else { "" });
            t.row(vec![Cell::new(format!("{}–{}", hm_of(Some(&e.at)), hm_of(Some(&e.until)))), Cell::new(lasted)]);
        }
        t.show(ui);
        ui.add_space(8.0);
    }

    if !st.breaks.is_empty() {
        widgets::heading(ui, tr("log_segments"));
        let head = vec![Cell::new(tr("log_what")), Cell::new(tr("log_time")), Cell::new(tr("main_plan")), Cell::new(tr("log_actual")), Cell::new(tr("log_over"))];
        let mut t = Table::new("cm-log-segments", head, &[false, false, true, true, true]);
        for b in &st.breaks {
            let end = b.end.as_deref().map_or_else(|| tr("stats_running").to_owned(), |e| hm_of(Some(e)));
            let over = if b.overrun_min >= 1.0 { format!("+{}", fmt_min(b.overrun_min)) } else { "—".into() };
            t.row(vec![
                Cell::new(&b.kind),
                Cell::new(format!("{}–{end}", hm_of(Some(&b.start)))),
                Cell::new(fmt_min(f64::from(b.planned_min))),
                Cell::new(fmt_min(b.actual_min)),
                Cell::new(over),
            ]);
        }
        t.show(ui);
        ui.add_space(8.0);
    }

    if st.single_timer_min > 0.0 {
        line(ui, tr("log_single_timer"), &fmt_min(st.single_timer_min));
    }
    if let Some(a) = &st.autolock {
        let delay = match a.start_delay_min {
            Some(min) => tr!("log_start_delay_min", min = min),
            None => tr("log_day_not_started").to_owned(),
        };
        line(ui, tr("log_autolock"), &format!("{} · {delay}", tr!("log_on_at", at = hm_of(Some(&a.at)))));
    }
    for ch in &st.autolock_changes {
        let off = tr("dialog_autolock_off");
        let text = tr!(
            "log_autolock_change",
            at = hm_of(Some(&ch.at)),
            profile = ch.profile.label(),
            from = ch.from.as_deref().unwrap_or(off),
            to = ch.to.as_deref().unwrap_or(off),
            date = date_label(&ch.from_date)
        );
        line(ui, tr("log_autolock_later"), &text);
    }
    let times = format!("{} {} {} {}", tr("log_started"), hm_of(st.started_at.as_deref()), tr("log_closed"), hm_of(st.completed_at.as_deref()));
    widgets::text(ui, TypeRole::BodySmall, &times, s.on_surface_variant);
}

/// A big number and its caption.
fn fact(ui: &mut Ui, value: String, key: String, alert: bool) {
    let s = Theme::get(ui.ctx()).scheme;
    ui.vertical(|ui| {
        ui.set_width(150.0);
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.label(TypeRole::HeadlineMedium.style().rich(value, if alert { s.error } else { s.on_surface }));
        widgets::text(ui, TypeRole::LabelSmall, &key, s.on_surface_variant);
    });
}

/// "**Autolock:** on at 13:00 · …"
fn line(ui: &mut Ui, label: &str, text: &str) {
    let s = Theme::get(ui.ctx()).scheme;
    let mut job = LayoutJob::default();
    job.append(label, 0.0, TextFormat::simple(TypeRole::TitleSmall.font_id(), s.on_surface));
    job.append(text, 4.0, TextFormat::simple(TypeRole::BodyMedium.font_id(), s.on_surface));
    ui.add(egui::Label::new(job).wrap());
}

/// Subjects by weekday, the totals under them and on the right.
fn week_table(ui: &mut Ui, w: &WeekStats, today: &str) {
    let s = Theme::get(ui.ctx()).scheme;
    let hours = |h: f64| if h > 0.0 { widgets::dec(h, 2) } else { String::new() };
    let mut head = vec![Cell::new(tr("stats_subject"))];
    for (i, d) in w.days.iter().enumerate().take(7) {
        let mut cell = Cell::new(weekday_short(i)).sub(Some(d.get(8..10).unwrap_or_default().to_owned()));
        if d == today {
            cell = cell.color(s.primary);
        }
        if w.time_off[i] {
            cell = cell.icon(Icon::Weekend, s.on_surface_variant).tip(tr("settings_time_off"));
        }
        head.push(cell);
    }
    head.push(Cell::new(tr("stats_tsv_total_row")));
    let mut right = vec![true; 9];
    right[0] = false;
    let mut t = Table::new("cm-log-week-table", head, &right);
    for sub in &w.subjects {
        let mut row = vec![Cell::new(&sub.name)];
        row.extend(sub.hours.iter().map(|&h| Cell::new(hours(h))));
        row.push(Cell::new(hours(sub.total)).strong());
        t.row(row);
    }
    let mut foot = vec![Cell::new(tr("stats_tsv_total_row")).strong()];
    foot.extend(w.day_totals.iter().map(|&h| Cell::new(hours(h)).strong()));
    foot.push(Cell::new(hours(w.total)).strong());
    t.foot(foot);
    // Wider than the window: it scrolls sideways.
    let need = t.natural_width(ui).max(560.0);
    if need > ui.available_width() {
        ScrollArea::horizontal().id_salt("cm-log-week-x").show(ui, |ui| {
            ui.set_width(need);
            t.show(ui);
        });
    } else {
        t.show(ui);
    }
}

/// Minutes as "1 h 5 min" in the interface language, rounded to a whole minute.
fn fmt_min(m: f64) -> String {
    widgets::dur(m.round() as i64 * MIN)
}

/// An ISO timestamp, not a word the stats put in its place.
fn is_iso(t: &str) -> bool {
    t.len() >= 16 && t.as_bytes()[0].is_ascii_digit()
}

/// "13:45" of an ISO timestamp, "—" without one.
fn hm_of(iso: Option<&str>) -> String {
    match iso {
        Some(t) if is_iso(t) => t[11..16].to_owned(),
        _ => "—".into(),
    }
}

fn parse(iso: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(iso.trim(), "%Y-%m-%d").ok()
}

/// The date `days` later (earlier when negative).
fn shift_date(iso: &str, days: i64) -> String {
    parse(iso).map_or_else(|| iso.to_owned(), |d| (d + Duration::days(days)).format("%Y-%m-%d").to_string())
}

/// "13 November · Friday" in the interface language.
fn date_label(iso: &str) -> String {
    match parse(iso) {
        Some(d) => format!("{} {} · {}", d.day(), month_long(d.month()), weekday_full(d.weekday().num_days_from_monday() as usize)),
        None => iso.to_owned(),
    }
}

/// "13 Nov".
fn short_date(iso: &str) -> String {
    match parse(iso) {
        Some(d) => format!("{} {}", d.day(), month_short(d.month())),
        None => iso.to_owned(),
    }
}

fn month_long(m: u32) -> &'static str {
    match m {
        1 => tr("log_january"),
        2 => tr("log_february"),
        3 => tr("log_march"),
        4 => tr("log_april"),
        5 => tr("log_may"),
        6 => tr("log_june"),
        7 => tr("log_july"),
        8 => tr("log_august"),
        9 => tr("log_september"),
        10 => tr("log_october"),
        11 => tr("log_november"),
        _ => tr("log_december"),
    }
}

fn month_short(m: u32) -> &'static str {
    match m {
        1 => tr("log_jan"),
        2 => tr("log_feb"),
        3 => tr("log_mar"),
        4 => tr("log_apr"),
        5 => tr("log_may"),
        6 => tr("log_jun"),
        7 => tr("log_jul"),
        8 => tr("log_aug"),
        9 => tr("log_sep"),
        10 => tr("log_oct"),
        11 => tr("log_nov"),
        _ => tr("log_dec"),
    }
}

/// Monday first.
fn weekday_full(i: usize) -> &'static str {
    match i {
        0 => tr("ui_monday"),
        1 => tr("ui_tuesday"),
        2 => tr("ui_wednesday"),
        3 => tr("ui_thursday"),
        4 => tr("ui_friday"),
        5 => tr("ui_saturday"),
        _ => tr("ui_sunday"),
    }
}

fn weekday_short(i: usize) -> &'static str {
    match i {
        0 => tr("ui_mon"),
        1 => tr("ui_tue"),
        2 => tr("ui_wed"),
        3 => tr("ui_thu"),
        4 => tr("ui_fri"),
        5 => tr("ui_sat"),
        _ => tr("ui_sun"),
    }
}
