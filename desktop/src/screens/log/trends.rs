//! "Тренды" tab inside the Log screen: multi-week focus analytics, streaks, start discipline,
//! weekly bar chart, 28-day consistency strip, subject shares, and searchable reflection feed.

use clockmanage_core::chrono::{Datelike, NaiveDate};
use clockmanage_core::clock::MIN;
use clockmanage_core::i18n::tr;
use clockmanage_core::stats::{DayBar, NoteEntry, SubjectTotal, TrendsStats, WeekBar};
use clockmanage_core::tr;
use egui::{Align, CornerRadius, Frame, Key, Layout, Margin, Rect, ScrollArea, Sense, Stroke, Ui, pos2, vec2};
use nikgob_md3e::components::{SearchBar, TooltipExt};
use nikgob_md3e::{Icon, Theme, TypeRole, lerp_color};

use super::seg::segmented;
use crate::widgets;

/// Events emitted by the Trends screen back to the parent Log screen.
#[derive(Default)]
pub struct TrendsOut {
    pub period_changed: bool,
    /// User clicked a day tile or reflection note and wants to jump to that day in the Days tab.
    pub open_day: Option<String>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Period {
    #[default]
    Days30,
    Days90,
    All,
}

impl Period {
    pub fn window_days(self) -> Option<usize> {
        match self {
            Period::Days30 => Some(30),
            Period::Days90 => Some(90),
            Period::All => None,
        }
    }

    pub fn index(self) -> usize {
        match self {
            Period::Days30 => 0,
            Period::Days90 => 1,
            Period::All => 2,
        }
    }

    pub fn from_index(i: usize) -> Self {
        match i {
            1 => Period::Days90,
            2 => Period::All,
            _ => Period::Days30,
        }
    }
}

pub fn show(
    ui: &mut Ui,
    st: &TrendsStats,
    period: &mut Period,
    notes_filter: &mut String,
) -> TrendsOut {
    let mut out = TrendsOut::default();
    let max_w = ui.available_width();
    ScrollArea::vertical().id_salt("cm-log-trends").auto_shrink([false, false]).show(ui, |ui| {
        let w = ui.available_width().min(max_w);
        ui.set_max_width(w);
        ui.spacing_mut().item_spacing.y = 16.0;

        // Period picker row.
        ui.horizontal(|ui| {
            let opts = [
                (tr("log_period_30d"), None),
                (tr("log_period_90d"), None),
                (tr("log_period_all"), None),
            ];
            if let Some(i) = segmented(ui, "log-trends-period", &opts, period.index()) {
                let next = Period::from_index(i);
                if next != *period {
                    *period = next;
                    out.period_changed = true;
                }
            }
        });

        // 4 KPI summary cards (4 columns on wide screens, 2x2 on narrow).
        kpi_grid(ui, st, w);

        // Weekly study hours bar chart + 28-day consistency strip.
        let wide = w >= 820.0;
        if wide {
            let gap = 16.0;
            let right_w = ((w - gap) * 0.38).clamp(276.0, 360.0);
            let left_w = (w - gap - right_w).max(320.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.allocate_ui_with_layout(vec2(left_w, 0.0), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(left_w);
                    weekly_chart_card(ui, &st.weekly_bars);
                });
                ui.add_space(gap);
                ui.allocate_ui_with_layout(vec2(right_w, 0.0), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(right_w);
                    if let Some(day) = rhythm_card(ui, &st.daily_bars) {
                        out.open_day = Some(day);
                    }
                });
            });
        } else {
            weekly_chart_card(ui, &st.weekly_bars);
            if let Some(day) = rhythm_card(ui, &st.daily_bars) {
                out.open_day = Some(day);
            }
        }

        // Subject distribution + Reflection notes feed.
        if !st.subjects.is_empty() {
            subjects_card(ui, &st.subjects);
        }
        if let Some(day) = notes_card(ui, &st.notes, notes_filter) {
            out.open_day = Some(day);
        }
        ui.add_space(16.0);
    });
    out
}

fn kpi_grid(ui: &mut Ui, st: &TrendsStats, total_w: f32) {
    let s = Theme::get(ui.ctx()).scheme;
    let total_dur = widgets::dur((st.total_actual_min * MIN as f64) as i64);
    let avg_dur = widgets::dur((st.avg_study_min * MIN as f64) as i64);
    let study_sub = tr!("log_kpi_avg_day", avg = avg_dur, days = st.study_days);

    let streak_val = tr!("log_kpi_days_val", n = st.clean_streak);
    let streak_sub = tr!("log_kpi_best_streak", n = st.best_clean_streak);

    let emg_val = st.total_emergencies.to_string();
    let emg_sub = if st.total_emergencies == 0 {
        tr("log_kpi_zero_emergencies").to_owned()
    } else {
        String::new()
    };
    let (emg_bg, emg_fg, emg_muted) = if st.total_emergencies > 0 {
        (s.error_container, s.on_error_container, s.on_error_container.gamma_multiply(0.8))
    } else {
        (s.surface_container_low, s.on_surface, s.on_surface_variant)
    };

    let delay_val = match st.avg_start_delay_min {
        Some(m) => widgets::dur((m * MIN as f64) as i64),
        None => tr("log_kpi_on_time").to_owned(),
    };
    let delay_sub = tr!("log_kpi_autolock_count", n = st.autolock_count);

    let cards = [
        (tr("log_kpi_study"), total_dur, study_sub, Icon::Timer, s.primary_container, s.on_primary_container, s.on_primary_container.gamma_multiply(0.8)),
        (tr("log_kpi_clean_streak"), streak_val, streak_sub, Icon::Bolt, s.secondary_container, s.on_secondary_container, s.on_secondary_container.gamma_multiply(0.8)),
        (tr("log_kpi_emergencies"), emg_val, emg_sub, Icon::Shield, emg_bg, emg_fg, emg_muted),
        (tr("log_kpi_start_discipline"), delay_val, delay_sub, Icon::Schedule, s.surface_container_low, s.on_surface, s.on_surface_variant),
    ];

    let gap = 12.0;
    let cols = if total_w >= 820.0 { 4 } else { 2 };
    let card_w = ((total_w - gap * (cols - 1) as f32) / cols as f32).max(140.0);

    for row in cards.chunks(cols) {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for (ci, (title, value, sub, icon, bg, fg, muted)) in row.iter().enumerate() {
                if ci > 0 {
                    ui.add_space(gap);
                }
                ui.allocate_ui_with_layout(vec2(card_w, 0.0), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(card_w);
                    Frame::new()
                        .fill(*bg)
                        .corner_radius(CornerRadius::same(20))
                        .inner_margin(Margin::symmetric(16, 14))
                        .show(ui, |ui| {
                            let inner_w = (card_w - 32.0).max(40.0);
                            ui.set_width(inner_w);
                            ui.set_min_height(88.0);
                            ui.spacing_mut().item_spacing.y = 4.0;
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                ui.add(icon.widget(false, *muted, 16.0));
                                ui.add(egui::Label::new(TypeRole::LabelMedium.style().rich(*title, *muted)).truncate());
                            });
                            ui.add_space(4.0);
                            ui.add(egui::Label::new(TypeRole::HeadlineSmall.emphasized().rich(value, *fg)).truncate());
                            ui.add(egui::Label::new(TypeRole::BodySmall.style().rich(sub, *muted)).wrap());
                        });
                });
            }
        });
    }
}

fn card_frame(ui: &mut Ui, title: &str, icon: Icon, body: impl FnOnce(&mut Ui)) {
    let s = Theme::get(ui.ctx()).scheme;
    Frame::new()
        .fill(s.surface_container_low)
        .corner_radius(CornerRadius::same(24))
        .inner_margin(Margin::symmetric(20, 18))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.add(icon.widget(false, s.primary, 20.0));
                ui.label(TypeRole::TitleMedium.emphasized().rich(title, s.on_surface));
            });
            ui.add_space(12.0);
            body(ui);
        });
}

fn weekly_chart_card(ui: &mut Ui, bars: &[WeekBar]) {
    card_frame(ui, tr("log_weekly_hours"), Icon::Equalizer, |ui| {
        let s = Theme::get(ui.ctx()).scheme;
        let max_h = bars.iter().map(|b| b.actual_min / 60.0).fold(0.0_f64, f64::max).max(1.0);
        let active_weeks: Vec<f64> = bars.iter().filter(|b| b.actual_min > 0.0).map(|b| b.actual_min / 60.0).collect();
        let avg_h = if active_weeks.is_empty() { 0.0 } else { active_weeks.iter().sum::<f64>() / active_weeks.len() as f64 };

        let chart_h = 156.0;
        let label_h = 22.0;
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), chart_h + label_h), Sense::hover());
        let plot = Rect::from_min_max(pos2(rect.left(), rect.top() + 12.0), pos2(rect.right(), rect.bottom() - label_h));
        let p = ui.painter();

        // Subtle baseline and labelled average reference line.
        p.line_segment([pos2(plot.left(), plot.bottom()), pos2(plot.right(), plot.bottom())], Stroke::new(1.0, s.outline_variant));
        if avg_h > 0.1 {
            let y_avg = plot.bottom() - ((avg_h / max_h) as f32 * plot.height()).clamp(2.0, plot.height());
            p.line_segment([pos2(plot.left(), y_avg), pos2(plot.right(), y_avg)], Stroke::new(1.0, s.primary.gamma_multiply(0.35)));
            let avg_lbl = tr!("log_weekly_avg", hours = widgets::dec(avg_h, 1));
            let ly = (y_avg - 8.0).max(rect.top() + 6.0);
            p.text(pos2(plot.right(), ly), egui::Align2::RIGHT_CENTER, avg_lbl, TypeRole::LabelSmall.font_id(), s.primary);
        }

        let n = bars.len().max(1);
        let slot_w = plot.width() / n as f32;
        let bar_w = (slot_w * 0.56).clamp(12.0, 42.0);

        for (i, b) in bars.iter().enumerate() {
            let hours = b.actual_min / 60.0;
            let frac = (hours / max_h) as f32;
            let cx = plot.left() + slot_w * (i as f32 + 0.5);
            let h = if hours > 0.0 { (frac * plot.height()).max(6.0) } else { 3.0 };
            let bar_r = Rect::from_min_max(pos2(cx - bar_w / 2.0, plot.bottom() - h), pos2(cx + bar_w / 2.0, plot.bottom()));
            let hit_r = Rect::from_min_max(pos2(cx - slot_w / 2.0, plot.top()), pos2(cx + slot_w / 2.0, rect.bottom()));
            let resp = ui.interact(hit_r, ui.id().with(("cm-wbar", i)), Sense::hover());

            let is_current = i + 1 == n;
            let fill = if hours <= 0.0 {
                s.surface_container_highest
            } else if is_current {
                s.primary
            } else if resp.hovered() {
                lerp_color(s.primary, s.primary_container, 0.25)
            } else {
                lerp_color(s.primary, s.surface_container_highest, 0.35)
            };
            let cr = CornerRadius { nw: 8, ne: 8, sw: 2, se: 2 };
            p.rect_filled(bar_r, cr, fill);

            // Tiny emergency dot above a week that had emergency accesses.
            if b.emergencies > 0 {
                p.circle_filled(pos2(cx, (bar_r.top() - 6.0).max(rect.top() + 4.0)), 3.0, s.error);
            }

            // Date label (DD.MM) below baseline.
            let short = if b.week_start.len() >= 10 { format!("{}.{}", &b.week_start[8..10], &b.week_start[5..7]) } else { b.week_start.clone() };
            let lcol = if is_current { s.on_surface } else { s.on_surface_variant };
            p.text(pos2(cx, plot.bottom() + 12.0), egui::Align2::CENTER_CENTER, &short, TypeRole::LabelSmall.font_id(), lcol);

            let tip = tr!(
                "log_week_bar_tip",
                date = short,
                hours = widgets::dec(hours, 1),
                days = b.study_days,
                emg = b.emergencies
            );
            let _ = resp.md3_tooltip(&tip, None);
        }
    });
}

fn short_weekday(date: &str) -> &'static str {
    let Ok(d) = NaiveDate::parse_from_str(date, "%Y-%m-%d") else {
        return "";
    };
    match d.weekday().num_days_from_monday() {
        0 => tr("ui_mon"),
        1 => tr("ui_tue"),
        2 => tr("ui_wed"),
        3 => tr("ui_thu"),
        4 => tr("ui_fri"),
        5 => tr("ui_sat"),
        _ => tr("ui_sun"),
    }
}

fn rhythm_card(ui: &mut Ui, days: &[DayBar]) -> Option<String> {
    let mut clicked_day = None;
    card_frame(ui, tr("log_daily_rhythm"), Icon::History, |ui| {
        let s = Theme::get(ui.ctx()).scheme;
        let max_m = days.iter().map(|d| d.actual_min).fold(0.0_f64, f64::max).max(120.0);
        // 4 rows x 7 columns = 28 days, with dynamic weekday headers matching each column.
        let cols = 7;
        let gap = 6.0;
        let cell = ((ui.available_width() - gap * (cols - 1) as f32) / cols as f32).clamp(18.0, 34.0);
        let grid_w = cols as f32 * cell + (cols - 1) as f32 * gap;
        let header_h = 16.0;
        let rows = days.len().div_ceil(cols);
        let total_h = header_h + 4.0 + rows as f32 * cell + (rows.saturating_sub(1)) as f32 * gap;
        let (rect, _) = ui.allocate_exact_size(vec2(grid_w, total_h), Sense::hover());
        let p = ui.painter();

        for c in 0..cols.min(days.len()) {
            let cx = rect.left() + c as f32 * (cell + gap) + cell * 0.5;
            p.text(pos2(cx, rect.top() + header_h * 0.5), egui::Align2::CENTER_CENTER, short_weekday(&days[c].date), TypeRole::LabelSmall.font_id(), s.on_surface_variant);
        }

        let grid_top = rect.top() + header_h + 4.0;
        for (idx, d) in days.iter().enumerate() {
            let r = idx / cols;
            let c = idx % cols;
            let min = pos2(rect.left() + c as f32 * (cell + gap), grid_top + r as f32 * (cell + gap));
            let tile = Rect::from_min_size(min, vec2(cell, cell));
            let can_open = d.started || d.actual_min > 0.0 || d.emergencies > 0;
            let mut resp = ui.interact(tile, ui.id().with(("cm-dtile", idx)), if can_open { Sense::click() } else { Sense::hover() });
            if can_open {
                resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            }

            let fill = if d.actual_min <= 0.0 {
                s.surface_container_highest
            } else {
                let k = (d.actual_min / max_m).clamp(0.18, 1.0) as f32;
                lerp_color(s.primary_container, s.primary, k)
            };
            p.rect_filled(tile, CornerRadius::same(7), fill);
            if resp.hovered() {
                p.rect_stroke(tile, CornerRadius::same(7), Stroke::new(1.5, s.on_surface), egui::StrokeKind::Inside);
            }
            if d.emergencies > 0 {
                p.circle_filled(pos2(tile.right() - 5.0, tile.top() + 5.0), 2.5, s.error);
            }
            let short = if d.date.len() >= 10 { format!("{}.{}", &d.date[8..10], &d.date[5..7]) } else { d.date.clone() };
            let actual = widgets::dur((d.actual_min * MIN as f64) as i64);
            let planned = widgets::dur(i64::from(d.planned_min) * MIN);
            let tip = tr!("log_day_tile_tip", date = short, actual = actual, planned = planned);
            let resp = resp.md3_tooltip(&tip, None);
            if can_open && resp.clicked() {
                clicked_day = Some(d.date.clone());
            }
        }

        // Compact legend: low -> high study intensity + emergency dot meaning.
        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
            ui.label(TypeRole::LabelSmall.style().rich(tr("log_rhythm_less"), s.on_surface_variant));
            for step in [0.0_f32, 0.25, 0.55, 0.8, 1.0] {
                let (sw, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                let fill = if step <= 0.0 { s.surface_container_highest } else { lerp_color(s.primary_container, s.primary, step) };
                ui.painter().rect_filled(sw, CornerRadius::same(3), fill);
            }
            ui.label(TypeRole::LabelSmall.style().rich(tr("log_rhythm_more"), s.on_surface_variant));
            ui.add_space(6.0);
            let (dot, _) = ui.allocate_exact_size(vec2(8.0, 10.0), Sense::hover());
            ui.painter().circle_filled(dot.center(), 2.5, s.error);
            ui.label(TypeRole::LabelSmall.style().rich(tr("log_rhythm_emergency"), s.on_surface_variant));
        });
    });
    clicked_day
}

fn subjects_card(ui: &mut Ui, subjects: &[SubjectTotal]) {
    card_frame(ui, tr("log_subjects_share"), Icon::List, |ui| {
        let s = Theme::get(ui.ctx()).scheme;
        ui.spacing_mut().item_spacing.y = 10.0;
        for subj in subjects.iter().take(8) {
            let pct = (subj.share * 100.0).round() as u32;
            let dur = widgets::dur((subj.actual_min * MIN as f64) as i64);
            ui.horizontal(|ui| {
                ui.label(TypeRole::BodyMedium.emphasized().rich(&subj.name, s.on_surface));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(TypeRole::BodySmall.style().rich(format!("{dur} · {pct}%"), s.on_surface_variant));
                });
            });
            let (track, _) = ui.allocate_exact_size(vec2(ui.available_width(), 8.0), Sense::hover());
            let p = ui.painter();
            p.rect_filled(track, CornerRadius::same(4), s.surface_container_highest);
            let fill_w = (track.width() * subj.share.clamp(0.0, 1.0)).max(6.0);
            let fill = Rect::from_min_size(track.min, vec2(fill_w, track.height()));
            p.rect_filled(fill, CornerRadius::same(4), s.primary);
        }
    });
}

fn notes_card(ui: &mut Ui, notes: &[NoteEntry], filter: &mut String) -> Option<String> {
    let mut clicked_day = None;
    card_frame(ui, tr("log_notes_feed"), Icon::Edit, |ui| {
        let s = Theme::get(ui.ctx()).scheme;
        let out = SearchBar::new("cm-trends-notes-search")
            .placeholder(tr("log_notes_search"))
            .width(ui.available_width().min(420.0))
            .shortcut(false)
            .show(ui, filter);
        if out.focused && ui.input(|i| i.key_pressed(Key::Escape)) {
            filter.clear();
            out.response.surrender_focus();
        }
        ui.add_space(10.0);

        let q = filter.trim().to_lowercase();
        let shown: Vec<&NoteEntry> = notes
            .iter()
            .filter(|n| q.is_empty() || n.note.to_lowercase().contains(&q) || n.block.to_lowercase().contains(&q) || n.date.contains(&q))
            .take(50)
            .collect();

        if shown.is_empty() {
            widgets::muted(ui, tr("log_notes_empty"));
            return;
        }
        ui.spacing_mut().item_spacing.y = 8.0;
        for (idx, entry) in shown.into_iter().enumerate() {
            let id = ui.id().with(("cm-trends-note", idx, &entry.date));
            let was_hovered = ui.ctx().data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
            let fill = if was_hovered { s.surface_container_high } else { s.surface_container };
            let frame_resp = Frame::new()
                .fill(fill)
                .corner_radius(CornerRadius::same(14))
                .inner_margin(Margin::symmetric(14, 10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let short = if entry.date.len() >= 10 { format!("{}.{}", &entry.date[8..10], &entry.date[5..7]) } else { entry.date.clone() };
                        ui.label(TypeRole::LabelMedium.style().rich(short, s.on_surface_variant));
                        Frame::new()
                            .fill(s.secondary_container)
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(8, 2))
                            .show(ui, |ui| {
                                ui.label(TypeRole::LabelSmall.emphasized().rich(&entry.block, s.on_secondary_container));
                            });
                    });
                    ui.add_space(4.0);
                    ui.add(egui::Label::new(TypeRole::BodyMedium.style().rich(&entry.note, s.on_surface)).wrap().selectable(false));
                })
                .response;
            let click = ui.interact(frame_resp.rect, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            ui.ctx().data_mut(|d| d.insert_temp(id, click.hovered()));
            if click.clicked() {
                clicked_day = Some(entry.date.clone());
            }
        }
    });
    clicked_day
}
