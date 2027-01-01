//! "Журнал": the list of days with each day's facts and tables (blocks, pauses, emergency
//! accesses, segments, the autolock), the week of journal hours by subject, and the export.

pub(super) mod seg;
mod table;
mod trends;

use std::sync::Arc;

use clockmanage_backend::{app, sport};
use clockmanage_backend::Shared;
use clockmanage_core::chrono::{Datelike, Duration, NaiveDate};
use clockmanage_core::clock::{self, MIN};
use clockmanage_core::config::DayKind;
use clockmanage_core::i18n::tr;
use clockmanage_core::stats::{DayStats, TrendsStats, WeekStats};
use clockmanage_core::tr;
use egui::text::LayoutJob;
use egui::{Color32, CornerRadius, Layout, Margin, Pos2, Rect, ScrollArea, Sense, Stroke, Ui, Vec2};
use nikgob_md3e::components::{anim, Button, IconButton, LoadingIndicator, Size, Style};
use nikgob_md3e::{lerp_color, with_opacity, Icon, Theme, TypeRole, TypeStyle};

use self::seg::{lay, segmented, state_layer, strong, text};
use self::table::{Cell, Table};
use super::Route;
use crate::app::{Ctx, Loader};
use crate::widgets;
use crate::widgets::doodle::Doodle;

/// From this width of the screen the list and a day's details stand side by side. (The web
/// splits from 740, where the tables of a day spill out of the details; here they keep room.)
const TWO_PANES: f32 = 900.0;
/// The details get at least this much next to the list: the blocks table fits.
const DETAIL_MIN: f32 = 560.0;
/// The list of days is this wide next to the details (`minmax(260px, 360px)`).
const LIST_W: f32 = 360.0;
/// Between the panes, and under them.
const GAP: f32 = 16.0;
/// Between the parts of a day's details (`.detail { gap: 20px }`).
const DETAIL_GAP: f32 = 20.0;
/// Today's numbers refresh this often while the log is open.
const REFRESH_MS: i64 = 30_000;

#[derive(Clone, Copy, Default, PartialEq)]
enum Mode {
    #[default]
    Days,
    Week,
    Trends,
}

impl Mode {
    fn from_u8(v: u8) -> Self {
        match v {
            1 => Mode::Week,
            2 => Mode::Trends,
            _ => Mode::Days,
        }
    }
    fn as_u8(self) -> u8 {
        match self {
            Mode::Days => 0,
            Mode::Week => 1,
            Mode::Trends => 2,
        }
    }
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

/// A finished workout of Sport, as the day's table shows it.
struct Workout {
    date: String,
    name: String,
    time: String,
    lasted: String,
    effort: Option<&'static str>,
}

/// All of them, by the day they began; none while Sport is off.
fn load_workouts(s: &Arc<Shared>) -> Result<Vec<Workout>, String> {
    let (cfg, tz, now) = (app::get_config(s).sport, app::get_config(s).tz_spec(), clock::now_ts());
    if !cfg.enabled {
        return Ok(vec![]);
    }
    let visits = sport::sport_state(s).journal.visits;
    let done = visits.into_iter().filter_map(|v| v.to.filter(|_| v.counts(now)).map(|to| (v, to)));
    Ok(done
        .map(|(v, to)| Workout {
            date: clock::local_date(v.from, tz).to_string(),
            time: format!("{}–{}", clock::hm(v.from, tz), clock::hm(to, tz)),
            lasted: widgets::dur(to - v.from),
            effort: v.effort.map(super::sport::level),
            name: if v.name.is_empty() { cfg.place.clone() } else { v.name },
        })
        .collect())
}

#[derive(Default)]
pub struct Log {
    mode: Mode,
    mode_loaded: bool,
    days_loader: Loader<Vec<Day>>,
    days: Option<Result<Vec<Day>, String>>,
    selected: Option<String>,
    /// A narrow window shows a day's details instead of the list.
    detail_open: bool,
    detail_loader: Loader<DayStats>,
    detail_for: Option<String>,
    detail: Option<Result<DayStats, String>>,
    workouts_loader: Loader<Vec<Workout>>,
    workouts: Vec<Workout>,
    /// Any date of the shown week; `None`: this week.
    week_of: Option<String>,
    week_loader: Loader<Week>,
    week: Option<Result<Week, String>>,
    trends_period: trends::Period,
    trends_loader: Loader<TrendsStats>,
    trends: Option<Result<TrendsStats, String>>,
    notes_filter: String,
    last_refresh: Option<i64>,
    sig: Option<DaySig>,
    empty_doodle: Option<Doodle>,
}

impl Log {
    pub fn entered(&mut self) {
        if !self.mode_loaded {
            self.mode_loaded = true;
            self.mode = Mode::from_u8(crate::winstate::get().log_tab);
        }
        self.last_refresh = None;
        self.empty_doodle = None;
        self.refresh();
    }

    pub fn sport_changed(&mut self) {
        self.workouts_loader.reload();
    }

    fn refresh(&mut self) {
        self.workouts_loader.reload();
        self.days_loader.reload();
        self.detail_loader.reload();
        self.week_loader.reload();
        self.trends_loader.reload();
    }

    pub fn show(&mut self, ui: &mut Ui, c: &mut Ctx<'_>) {
        if !self.mode_loaded {
            self.mode_loaded = true;
            self.mode = Mode::from_u8(crate::winstate::get().log_tab);
        }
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
        ui.add_space(GAP);
        match self.mode {
            Mode::Days => self.days_body(ui, c),
            Mode::Week => self.week_body(ui, c),
            Mode::Trends => self.trends_body(ui, c),
        }
    }

    /// Take whatever finished loading.
    fn pull(&mut self, c: &Ctx<'_>) {
        match self.mode {
            Mode::Days => {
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
                if let Some(Ok(w)) = self.workouts_loader.get(c, load_workouts).and_then(|mut g| g.take()) {
                    self.workouts = w;
                }
            }
            Mode::Week => {
                let date = self.week_of.clone();
                if let Some(r) = self.week_loader.get(c, move |s| app::week(s, date.as_deref())).and_then(|mut g| g.take()) {
                    self.week = Some(r);
                }
            }
            Mode::Trends => {
                let win = self.trends_period.window_days();
                if let Some(r) = self.trends_loader.get(c, move |s| Ok(app::trends_stats(s, win))).and_then(|mut g| g.take()) {
                    self.trends = Some(r);
                }
            }
        }
    }

    /// [✓ Days | Week | Trends] here, and the export in the top bar (as the web puts it).
    fn top_row(&mut self, ui: &mut Ui, c: &mut Ctx<'_>) {
        c.top_actions(ui, |ui| {
            for (label, format) in [("CSV", "csv"), ("JSON", "json")] {
                if ui.add(Button::new(label).icon(Icon::Download).style(Style::Text).size(Size::S).id_salt(("cm-log-export", format))).clicked() {
                    c.run_say(move |s| app::export_log(s, format.to_owned()).map(|path| format!("{}: {path}", tr("log_saved"))));
                }
            }
        });
        let opts = [
            (tr("log_days"), None),
            (tr("log_week"), Some(tr("log_journal_hours_by_subject_for_the"))),
            (tr("log_trends"), None),
        ];
        let sel = self.mode.as_u8() as usize;
        if let Some(i) = segmented(ui, "log-mode", &opts, sel) {
            self.set_mode(Mode::from_u8(i as u8));
        }
    }

    fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
        crate::winstate::update(|st| st.log_tab = mode.as_u8());
        match mode {
            Mode::Week => self.week_loader.reload(),
            Mode::Trends => self.trends_loader.reload(),
            Mode::Days => {
                self.days_loader.reload();
                self.detail_loader.reload();
            }
        }
    }

    fn trends_body(&mut self, ui: &mut Ui, c: &mut Ctx<'_>) {
        let s = Theme::get(ui.ctx()).scheme;
        let data = match &self.trends {
            None => return loading(ui),
            Some(Err(e)) => {
                widgets::text(ui, TypeRole::BodyLarge, e, s.on_surface);
                return;
            }
            Some(Ok(st)) => st.clone(),
        };
        if data.study_days == 0 && data.notes.is_empty() && data.weekly_bars.iter().all(|w| w.actual_min == 0.0) {
            ScrollArea::vertical().id_salt("cm-log-trends-empty").auto_shrink([false, false]).show(ui, |ui| empty(ui, c, &mut self.empty_doodle));
            return;
        }
        let res = trends::show(ui, &data, &mut self.trends_period, &mut self.notes_filter);
        if res.period_changed {
            self.trends_loader.reload();
        }
        if let Some(date) = res.open_day {
            self.selected = Some(date);
            self.detail_open = true;
            self.set_mode(Mode::Days);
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
            ScrollArea::vertical().id_salt("cm-log-empty").auto_shrink([false, false]).show(ui, |ui| empty(ui, c, &mut self.empty_doodle));
            return;
        }
        let w = ui.available_width();
        // The panes are as tall as what they hold, and scroll on their own past the window.
        let max_h = (ui.available_height() - GAP).max(160.0);
        if w >= TWO_PANES {
            let list_w = (w - GAP - DETAIL_MIN).clamp(260.0, LIST_W);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = GAP;
                pane(ui, "cm-log-days", list_w, max_h, 8.0, |ui| self.list(ui, &days));
                let rest = ui.available_width();
                pane(ui, "cm-log-detail", rest, max_h, 24.0, |ui| self.detail(ui, false));
            });
        } else if self.detail_open {
            pane(ui, "cm-log-detail", w, max_h, 24.0, |ui| self.detail(ui, true));
        } else {
            pane(ui, "cm-log-days", w, max_h, 8.0, |ui| self.list(ui, &days));
        }
    }

    fn list(&mut self, ui: &mut Ui, days: &[Day]) {
        ui.spacing_mut().item_spacing.y = 0.0;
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
        ui.spacing_mut().item_spacing.y = 0.0;
        if narrow {
            ui.horizontal(|ui| {
                // The web's "up" arrow: back up to the list.
                if ui.add(Button::new(tr("log_all_days")).icon(Icon::Up).style(Style::Text).size(Size::S)).clicked() {
                    self.detail_open = false;
                }
            });
            ui.add_space(DETAIL_GAP - 8.0);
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
            Some(Ok(st)) => day_detail(ui, st, &self.workouts),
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
            egui::Frame::new().fill(s.surface_container_low).corner_radius(CornerRadius::same(28)).inner_margin(Margin::symmetric(24, 20)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 16.0;
                // ← 10 Nov – 16 Nov → [time off] [Copy as a table]
                let mut shift = 0;
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                    if ui.add(IconButton::new(Icon::ArrowBack).tooltip(tr("log_previous_week")).id_salt("cm-log-prev")).clicked() {
                        shift = -7;
                    }
                    let range = format!("{} – {}", short_date(w.days.first().map_or("", |d| d.as_str())), short_date(w.days.last().map_or("", |d| d.as_str())));
                    ui.label(TypeRole::TitleLarge.style().rich(range, s.on_surface));
                    if ui.add(IconButton::new(Icon::ArrowForward).tooltip(tr("log_next_week")).id_salt("cm-log-next")).clicked() {
                        shift = 7;
                    }
                    if w.time_off.iter().any(|&o| o) {
                        chip(ui, Icon::Weekend, tr("settings_time_off"));
                    }
                    let has_subjects = !w.subjects.is_empty();
                    let b = Button::new(tr("log_copy_as_a_table")).icon(Icon::Copy).style(Style::Tonal).size(Size::S).enabled(has_subjects);
                    if ui.add(b).clicked() && has_subjects {
                        ui.ctx().copy_text(tsv.clone());
                        c.say(tr("log_copied_paste_it_into_a_spreadsheet"));
                    }
                });
                if shift != 0 {
                    let from = self.week_of.clone().unwrap_or_else(|| today.clone());
                    self.week_of = Some(shift_date(&from, shift));
                    self.week_loader = Loader::default();
                }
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

/// A rounded surface `width` wide, as tall as its content up to `max_h`, scrolling past it.
fn pane(ui: &mut Ui, id: &str, width: f32, max_h: f32, margin: f32, add: impl FnOnce(&mut Ui)) {
    let s = Theme::get(ui.ctx()).scheme;
    let top_down = Layout::top_down(egui::Align::Min);
    // Top to bottom inside, whatever the layout around (the panes stand in a row).
    ui.allocate_ui_with_layout(Vec2::new(width, max_h), top_down, |ui| {
        // The scroll bar runs in the right margin, not over the content.
        let m = margin as i8;
        egui::Frame::new().fill(s.surface_container_low).corner_radius(CornerRadius::same(28)).inner_margin(Margin { left: m, right: 0, top: m, bottom: m }).show(ui, |ui| {
            ui.set_width(width - margin);
            ScrollArea::vertical().id_salt(id).max_height(max_h - margin * 2.0).auto_shrink([false, true]).show(ui, |ui| {
                ui.with_layout(top_down, |ui| {
                    ui.set_width(width - margin * 2.0);
                    add(ui);
                });
            });
        });
    });
}

fn loading(ui: &mut Ui) {
    ui.vertical_centered(|ui| {
        ui.add_space(32.0);
        ui.add(LoadingIndicator::new());
    });
}

/// No day with any work yet: what will be here, and the way to the timer (`.empty`).
fn empty(ui: &mut Ui, c: &mut Ctx<'_>, doodle: &mut Option<Doodle>) {
    let s = Theme::get(ui.ctx()).scheme;
    ui.vertical_centered(|ui| {
        ui.spacing_mut().item_spacing.y = 12.0;
        ui.add_space(48.0);
        let now = ui.input(|i| i.time);
        doodle.get_or_insert_with(|| Doodle::new("empty", 0, now, 900.0, true)).show(ui, 180.0);
        ui.label(TypeRole::HeadlineSmall.style().rich(tr("log_the_log_is_empty_so_far"), s.on_surface));
        ui.scope(|ui| {
            ui.set_max_width(560.0);
            widgets::text(ui, TypeRole::BodyLarge, tr("log_the_actual_time_of_every_day"), s.on_surface_variant);
        });
        if ui.add(Button::new(tr("log_to_the_timer")).icon(Icon::Play).style(Style::Filled)).clicked() {
            *c.navigate = Some(Route::Today);
        }
        ui.add_space(48.0);
    });
}

/// `.chip.input` without a remove button: an icon and a label in an outlined pill.
fn chip(ui: &mut Ui, icon: Icon, label: &str) {
    let s = Theme::get(ui.ctx()).scheme;
    let label = text(ui, TypeRole::LabelLarge.style(), label, s.on_surface, f32::INFINITY);
    let size = Vec2::new(12.0 + 18.0 + 8.0 + label.size().x + 12.0, 32.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_stroke(rect, CornerRadius::same(16), Stroke::new(1.0, s.outline_variant), egui::StrokeKind::Inside);
    let ir = Rect::from_center_size(Pos2::new(rect.left() + 12.0 + 9.0, rect.center().y), Vec2::splat(18.0));
    icon.widget(false, s.on_surface, 18.0).paint_at(ui, ir);
    label.paint(ui.painter(), Pos2::new(ir.right() + 8.0, rect.center().y - label.size().y / 2.0), s.on_surface);
}

/// "13 November · Friday": the date and its weekday, the actual of the planned, a bar, the blocks
/// (`.day-row`).
fn day_row(ui: &mut Ui, d: &Day, selected: bool) -> egui::Response {
    let theme = Theme::get(ui.ctx());
    let s = theme.scheme;
    let id = ui.id().with(("cm-log-day", &d.date));
    // The chosen row fills in.
    let on = anim::fraction(ui.ctx(), id.with("sel"), if selected { 1.0 } else { 0.0 }, theme.motion.default_effects).clamp(0.0, 1.0);
    let fg = lerp_color(s.on_surface, s.on_secondary_container, on);
    let muted = lerp_color(s.on_surface_variant, s.on_secondary_container, on);
    let width = ui.available_width();
    let pad = Vec2::new(16.0, 12.0);
    let inner = width - pad.x * 2.0;
    let numbers = text(ui, TypeRole::BodyMedium.style(), format!("{} / {}", fmt_min(d.actual_min), fmt_min(d.planned_min)), muted, f32::INFINITY);
    let date = text(ui, strong(TypeRole::TitleMedium), date_label(&d.date), fg, (inner - numbers.size().x - 12.0).max(40.0));
    // "3/4 blocks · light · emergency ×1 · pauses 2", the emergencies in red.
    let small = TypeRole::BodySmall.style();
    let mut job = LayoutJob::default();
    let add = |job: &mut LayoutJob, t: &str, style: TypeStyle, color: Color32| job.append(t, 0.0, style.text_format(color));
    add(&mut job, &format!("{}/{} {}", d.blocks_done, d.blocks, tr("log_blocks")), small, s.on_surface_variant);
    if d.kind != DayKind::Full {
        add(&mut job, &format!(" · {}", d.kind.label().to_lowercase()), small, s.on_surface_variant);
    }
    if d.emergencies > 0 {
        add(&mut job, " · ", small, s.on_surface_variant);
        add(&mut job, &format!("{}{}", tr("log_emergency"), d.emergencies), TypeStyle { weight: 600, ..small }, s.error);
    }
    if d.pauses > 0 {
        add(&mut job, &format!(" · {} {}", tr("log_pauses"), d.pauses), small, s.on_surface_variant);
    }
    job.wrap.max_width = inner;
    let flags = lay(ui, job, small);
    let (row_gap, bar_h) = (6.0, 4.0);
    let top_h = date.size().y.max(numbers.size().y);
    let h = pad.y * 2.0 + top_h + row_gap + bar_h + row_gap + flags.size().y;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, h), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let painter = ui.painter();
    let radius = CornerRadius::same(16);
    if on > 0.0 {
        painter.rect_filled(rect, radius, with_opacity(s.secondary_container, on));
    }
    state_layer(ui, &resp, rect, radius, fg);
    let mut y = rect.top() + pad.y;
    date.paint(painter, Pos2::new(rect.left() + pad.x, y), fg);
    // The numbers' line sits on the date's first line.
    numbers.paint(painter, Pos2::new(rect.right() - pad.x - numbers.size().x, y + (date.line() - numbers.size().y) / 2.0), muted);
    y += top_h + row_gap;
    let track = Rect::from_min_size(Pos2::new(rect.left() + pad.x, y), Vec2::new(inner, bar_h));
    let frac = if d.planned_min > 0.0 { (d.actual_min / d.planned_min).min(1.0) as f32 } else { 0.0 };
    // The bar fills from empty the first time it shows (`.linear` scales in).
    let fid = id.with("bar");
    anim::fraction_starts_at(ui.ctx(), fid, 0.0);
    let frac = anim::fraction(ui.ctx(), fid, frac, theme.motion.slow_effects).clamp(0.0, 1.0);
    let rr = CornerRadius::same(2);
    painter.rect_filled(track, rr, lerp_color(s.surface_container_highest, s.primary, 0.16));
    if frac > 0.0 {
        painter.rect_filled(Rect::from_min_size(track.min, Vec2::new(inner * frac, bar_h)), rr, s.primary);
    }
    y += bar_h + row_gap;
    flags.paint(painter, Pos2::new(rect.left() + pad.x, y), s.on_surface_variant);
    resp
}

/// One day: the facts, then the tables of what happened (`.detail`).
fn day_detail(ui: &mut Ui, st: &DayStats, workouts: &[Workout]) {
    let s = Theme::get(ui.ctx()).scheme;
    let gap = |ui: &mut Ui| ui.add_space(DETAIL_GAP);
    widgets::text(ui, TypeRole::HeadlineMedium, &date_label(&st.date), s.on_surface);
    // The kind of day hugs the date (`margin-top: -12px`).
    ui.add_space(DETAIL_GAP - 12.0);
    let kind = format!("{} {}{}", st.kind.label(), tr("log_day"), if st.study_day { "" } else { tr("log_no_lock") });
    widgets::muted(ui, &kind);
    gap(ui);

    // The facts: actual of planned, pauses, access on pause (older days only), emergencies.
    let mut facts = vec![
        (fmt_min(st.actual_min), format!("{} {}", tr("log_actual_of"), fmt_min(f64::from(st.planned_min)).to_uppercase()), false),
        (st.pauses_count.to_string(), format!("{} {}", tr("log_fact_pauses"), fmt_min(st.pauses_min).to_uppercase()), false),
    ];
    if st.pause_access_min > 0.0 {
        let ext = if st.pause_access_extensions > 0 { format!(" · +{}", st.pause_access_extensions) } else { String::new() };
        facts.push((fmt_min(st.pause_access_min), format!("{}{ext}", tr("log_access_on_pause")), false));
    }
    facts.push((st.emergency_count.to_string(), tr("log_emergency_accesses").to_owned(), st.emergency_count > 0));
    facts_grid(ui, &facts);

    if !st.blocks.is_empty() {
        gap(ui);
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
    }

    if !st.pauses.is_empty() {
        gap(ui);
        // Access on pause is gone since 0.5.0: its column shows up for older days only.
        let access = st.pauses.iter().any(|p| p.access_min > 0.0);
        sub_heading(ui, tr("log_pauses_title"));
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
    }

    if !st.emergencies.is_empty() {
        gap(ui);
        sub_heading(ui, tr("log_emergency_accesses_title"));
        let mut t = Table::new("cm-log-emergencies", vec![Cell::new(tr("log_time")), Cell::new(tr("log_duration"))], &[false, true]);
        for e in &st.emergencies {
            let lasted = format!("{}{}", fmt_min(e.minutes), if e.ended_early { tr("log_closed_early") } else { "" });
            t.row(vec![Cell::new(format!("{}–{}", hm_of(Some(&e.at)), hm_of(Some(&e.until)))), Cell::new(lasted)]);
        }
        t.show(ui);
    }

    if !st.breaks.is_empty() {
        gap(ui);
        sub_heading(ui, tr("log_segments"));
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
    }

    let mut done = workouts.iter().filter(|w| w.date == st.date).peekable();
    if done.peek().is_some() {
        gap(ui);
        sub_heading(ui, tr("sport_workouts"));
        let mut t = Table::new("cm-log-workouts", vec![Cell::new(tr("log_what")), Cell::new(tr("log_time")), Cell::new(tr("log_lasted"))], &[false, false, true]);
        for w in done {
            t.row(vec![Cell::new(&w.name).sub(w.effort.map(str::to_owned)), Cell::new(&w.time), Cell::new(&w.lasted)]);
        }
        t.show(ui);
    }

    if st.single_timer_min > 0.0 {
        gap(ui);
        line(ui, tr("log_single_timer"), &fmt_min(st.single_timer_min));
    }
    if let Some(a) = &st.autolock {
        gap(ui);
        let delay = match a.start_delay_min {
            Some(min) => tr!("log_start_delay_min", min = min),
            None => tr("log_day_not_started").to_owned(),
        };
        line(ui, tr("log_autolock"), &format!("{} · {delay}", tr!("log_on_at", at = hm_of(Some(&a.at)))));
    }
    for ch in &st.autolock_changes {
        gap(ui);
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
    gap(ui);
    let times = format!("{} {} {} {}", tr("log_started"), hm_of(st.started_at.as_deref()), tr("log_closed"), hm_of(st.completed_at.as_deref()));
    widgets::text(ui, TypeRole::BodySmall, &times, s.on_surface_variant);
}

/// The facts as `.facts`: columns at least 150 wide sharing the row, wrapping when narrow.
fn facts_grid(ui: &mut Ui, facts: &[(String, String, bool)]) {
    const MIN_W: f32 = 150.0;
    const COL_GAP: f32 = 24.0;
    const ROW_GAP: f32 = 16.0;
    let s = Theme::get(ui.ctx()).scheme;
    let w = ui.available_width();
    let fit = (((w + COL_GAP) / (MIN_W + COL_GAP)).floor() as usize).max(1);
    let cols = facts.len().min(fit).max(1);
    let col_w = (w - COL_GAP * (cols - 1) as f32) / cols as f32;
    for (r, chunk) in facts.chunks(cols).enumerate() {
        if r > 0 {
            ui.add_space(ROW_GAP);
        }
        let laid: Vec<_> = chunk
            .iter()
            .map(|(v, k, alert)| {
                let value = text(ui, TypeRole::HeadlineMedium.style(), v.clone(), if *alert { s.error } else { s.on_surface }, f32::INFINITY);
                let key = text(ui, strong(TypeRole::LabelMedium), k.clone(), s.on_surface_variant, col_w);
                (value, key)
            })
            .collect();
        let h = laid.iter().map(|(v, k)| v.size().y + k.size().y).fold(0.0, f32::max);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
        for (i, (v, k)) in laid.into_iter().enumerate() {
            let x = rect.left() + i as f32 * (col_w + COL_GAP);
            let vh = v.size().y;
            v.paint(ui.painter(), Pos2::new(x, rect.top()), Color32::PLACEHOLDER);
            k.paint(ui.painter(), Pos2::new(x, rect.top() + vh), Color32::PLACEHOLDER);
        }
    }
}

/// A table's heading (`h3.title-m`, 8 px over the table).
fn sub_heading(ui: &mut Ui, text: &str) {
    let s = Theme::get(ui.ctx()).scheme;
    ui.label(strong(TypeRole::TitleMedium).rich(text, s.on_surface));
    ui.add_space(8.0);
}

/// "**Autolock:** on at 13:00 · …"
fn line(ui: &mut Ui, label: &str, text: &str) {
    let s = Theme::get(ui.ctx()).scheme;
    let body = TypeRole::BodyMedium.style();
    let mut job = LayoutJob::default();
    job.append(label, 0.0, TypeStyle { weight: 700, ..body }.text_format(s.on_surface));
    job.append(&format!(" {text}"), 0.0, body.text_format(s.on_surface));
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
        if w.time_off.get(i).copied().unwrap_or(false) {
            cell = cell.icon(Icon::Weekend, s.on_surface_variant).tip(tr("settings_time_off"));
        }
        head.push(cell);
    }
    head.push(Cell::new(tr("stats_tsv_total_row")));
    let mut right = vec![true; 9];
    right[0] = false;
    // Each day and the total take 9 % of the width, the subjects the rest (`.wk-t`).
    let mut t = Table::new("cm-log-week-table", head, &right).share_rest(0.09);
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
    t.show(ui);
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
pub(super) fn date_label(iso: &str) -> String {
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

pub(super) fn month_short(m: u32) -> &'static str {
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
