//! The time zone at the top, then the week: the type of each weekday, the three profiles and
//! the time off.

use clockmanage_core::chrono::{Datelike, Days, NaiveDate};
use clockmanage_core::config::{DayKind, TimeOff};
use clockmanage_core::i18n::tr;
use clockmanage_core::tr;
use egui::{Color32, CornerRadius, Sense, Stroke, Ui};
use nikgob_md3e::components::{IconButton, InputChip, Menu, MenuItem, Size, Style};
use nikgob_md3e::{Icon, Theme, TypeRole};

use super::{btn, row, section, switch, tip, tz, Settings};
use crate::app::Ctx;
use crate::screens::Route;
use crate::widgets;

pub fn kind_icon(k: DayKind) -> Icon {
    match k {
        DayKind::Full => Icon::Bolt,
        DayKind::Light => Icon::Eco,
        DayKind::Off => Icon::Weekend,
    }
}

pub fn weekday(i: usize) -> &'static str {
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

/// "13.11" (the same short date the backend writes).
fn short(d: NaiveDate) -> String {
    d.format("%d.%m").to_string()
}

/// "26.10 – 01.11", one date when it is one day.
pub fn range_label(from: NaiveDate, to: NaiveDate) -> String {
    if from == to {
        short(from)
    } else {
        format!("{} – {}", short(from), short(to))
    }
}

fn tip_tz() -> &'static str {
    tr("settings_the_day_end_dates_and_the")
}

impl Settings {
    pub(super) fn week(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, cfg: &mut clockmanage_core::Config) {
        let snap = c.snap;
        let v = &snap.view;
        let locked = v.lock.base;
        // The time zone: only outside the lock.
        section(ui, None, None, |ui| {
            let mut pick = None;
            row(ui, tr("settings_time_zone"), Some(tip_tz()), None, |ui| pick = tz::picker(ui, cfg.tz_offset_min, !locked));
            if let Some(o) = pick {
                cfg.tz_offset_min = o;
                self.save(c, cfg, None);
            }
        });

        section(ui, Some(tr("log_week")), None, |ui| {
            self.week_tiles(ui, c, cfg, locked);
            ui.add_space(8.0);
            self.profiles(ui, c, cfg);
            ui.add_space(4.0);
            self.time_off(ui, c, cfg);
        });
    }

    fn week_tiles(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, cfg: &mut clockmanage_core::Config, locked: bool) {
        let s = Theme::get(ui.ctx()).scheme;
        let snap = c.snap;
        let v = &snap.view;
        let gap = 8.0;
        let w = ((ui.available_width() - gap * 6.0) / 7.0).max(40.0);
        let mut picked: Option<(usize, DayKind)> = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for i in 0..7 {
                let k = cfg.week[i];
                let today = i == v.weekday;
                let (fill, fg) = colors(ui, k);
                let (rect, r) = ui.allocate_exact_size(egui::vec2(w, 84.0), Sense::click());
                let fill = if r.hovered() { nikgob_md3e::with_opacity(fill, 0.85) } else { fill };
                ui.painter().rect_filled(rect, CornerRadius::same(16), fill);
                if today {
                    ui.painter().rect_stroke(rect, CornerRadius::same(16), Stroke::new(2.0, s.primary), egui::StrokeKind::Inside);
                }
                let p = ui.painter();
                p.text(rect.center_top() + egui::vec2(0.0, 16.0), egui::Align2::CENTER_CENTER, weekday(i), TypeRole::LabelLarge.font_id(), fg);
                let icon_rect = egui::Rect::from_center_size(rect.center() + egui::vec2(0.0, 2.0), egui::vec2(22.0, 22.0));
                kind_icon(k).widget(true, fg, 22.0).paint_at(ui, icon_rect);
                p.text(rect.center_bottom() - egui::vec2(0.0, 16.0), egui::Align2::CENTER_CENTER, k.label(), TypeRole::LabelSmall.font_id(), fg);
                let mark = if today { tr("settings_today_mark") } else { "" };
                tip(&r, &tr!("settings_day_click_to_change", day = weekday_full(i), today = mark, kind = k.label().to_lowercase()));
                // The day's type: a menu of the three, each with its plan.
                let mut menu = Menu::new(("cm-week-kind", i));
                let title = weekday_full(i);
                let mut cs = title.chars();
                let title = cs.next().map(|f| f.to_uppercase().collect::<String>() + cs.as_str()).unwrap_or_default();
                menu = menu.group_label(title);
                for kk in DayKind::ALL {
                    let p = cfg.profile(kk);
                    let sub = crate::screens::plan::summary(&p.plan) + if p.block { "" } else { tr("log_no_lock") };
                    menu = menu.item(MenuItem::new(format!("{} · {sub}", kk.label())).icon(kind_icon(kk)).selected(kk == k));
                }
                if let Some(n) = menu.attach(&r) {
                    let kk = DayKind::ALL[n];
                    if kk != k {
                        picked = Some((i, kk));
                    }
                }
            }
        });
        if let Some((i, kind)) = picked {
            cfg.week[i] = kind;
            // During the lock (the autolock too) today only takes a stricter kind; a lighter
            // one waits for next week.
            let follows = v.can.lighter_kind || kind > v.kind;
            let ok = (i == v.weekday && !v.started && follows).then(|| tr!("settings_today_is_a_day_plan_updated", kind = kind.label().to_lowercase()));
            self.save(c, cfg, ok);
        }
        ui.add_space(8.0);
        // The legend, and what a click does.
        ui.horizontal_wrapped(|ui| {
            for k in DayKind::ALL {
                let (fill, _) = colors(ui, k);
                let (r, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 6.0, fill);
                ui.label(TypeRole::BodySmall.style().rich(k.label(), s.on_surface_variant));
                ui.add_space(8.0);
            }
            ui.add_space(8.0);
            let hint = if locked { tr("settings_today_is_running_changes_apply_to") } else { tr("settings_click_a_day_to_pick_its") };
            ui.label(TypeRole::BodySmall.style().rich(hint, s.on_surface_variant));
        });
    }

    /// The three profiles: each one's plan and whether such a day locks.
    fn profiles(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, cfg: &mut clockmanage_core::Config) {
        let s = Theme::get(ui.ctx()).scheme;
        for k in DayKind::ALL {
            let p = cfg.profile(k).clone();
            let summary = crate::screens::plan::summary(&p.plan);
            let mut flip = None;
            let mut plan = false;
            ui.horizontal(|ui| {
                ui.add(kind_icon(k).widget(false, s.on_surface_variant, 24.0));
                ui.add_space(4.0);
                egui::Sides::new().shrink_left().truncate().height(48.0).show(
                    ui,
                    |ui| {
                        ui.vertical(|ui| {
                            ui.label(TypeRole::BodyLarge.style().rich(k.label(), s.on_surface));
                            ui.add(egui::Label::new(TypeRole::BodyMedium.style().rich(&summary, s.on_surface_variant)).truncate()).on_hover_text(&summary);
                        });
                    },
                    |ui| {
                        flip = switch(ui, &format!("block-{}", k.key()), p.block, &format!("{}: {}", tr("settings_lock"), k.label()), Some(tr("settings_on_such_a_day_start_day")), true);
                        super::small(ui, tr("day_block"));
                        ui.add_space(8.0);
                        let r = btn(ui, tr("main_plan"), Some(Icon::Edit), nikgob_md3e::components::Style::Text, true);
                        tip(&r, tr("settings_every_such_day_starts_with_this"));
                        plan = r.clicked();
                    },
                );
            });
            if plan {
                // The plan screen opens on this profile's template.
                crate::screens::plan::open_template(ui.ctx(), k);
                *c.navigate = Some(Route::Plan);
            }
            if let Some(on) = flip {
                cfg.profiles.get_mut(k).block = on;
                self.save(c, cfg, None);
            }
        }
    }

    /// Time off: what isn't over yet, and two dates to add more.
    fn time_off(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, cfg: &mut clockmanage_core::Config) {
        let s = Theme::get(ui.ctx()).scheme;
        let snap = c.snap;
        let v = &snap.view;
        let Ok(today) = NaiveDate::parse_from_str(&v.date, "%Y-%m-%d") else { return };
        // Past time off stays in the config for the journal; here only what isn't over yet.
        let now: Vec<TimeOff> = cfg.time_off.iter().filter(|t| t.to >= today).copied().collect();
        let mut drop = None;
        ui.horizontal(|ui| {
            ui.add(Icon::Weekend.widget(false, s.on_surface_variant, 24.0));
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    ui.label(TypeRole::BodyLarge.style().rich(tr("settings_time_off"), s.on_surface));
                    super::info(ui, tr("settings_every_day_of_time_off_is"));
                });
                if now.is_empty() {
                    widgets::muted(ui, tr("settings_pick_days_to_rest_from_study"));
                } else {
                    ui.horizontal_wrapped(|ui| {
                        for t in &now {
                            let range = range_label(t.from, t.to);
                            let out = InputChip::new(range.clone()).removable(true).id_salt(("cm-off", t.from)).show(ui);
                            tip(&out.response, &tr!("settings_take_out_time_off", range = range));
                            if out.removed {
                                drop = Some(*t);
                            }
                        }
                    });
                }
            });
        });
        if let Some(t) = drop {
            cfg.time_off.retain(|x| x.from != t.from);
            self.save(c, cfg, Some(tr!("settings_time_off_taken_out", range = range_label(t.from, t.to))));
        }
        // The dates typed for new time off stay until they are added.
        let from = self.off_from.filter(|d| *d >= today).unwrap_or(today);
        let to = self.off_to.filter(|d| *d >= from).unwrap_or_else(|| from.checked_add_days(Days::new(6)).unwrap_or(from));
        let mut add = false;
        ui.horizontal_wrapped(|ui| {
            ui.add_space(32.0);
            ui.label(TypeRole::BodyMedium.style().rich(tr("settings_from"), s.on_surface));
            if let Some(d) = date_step(ui, "from", from, today, tr("settings_first_day_of_time_off")) {
                self.off_from = Some(d);
                // The last day follows the first: never before it.
                if self.off_to.is_some_and(|t| t < d) || self.off_to.is_none() && to < d {
                    self.off_to = Some(d);
                }
            }
            ui.add_space(8.0);
            ui.label(TypeRole::BodyMedium.style().rich(tr("settings_to"), s.on_surface));
            if let Some(d) = date_step(ui, "to", to, from, tr("settings_last_day_of_time_off")) {
                self.off_to = Some(d);
            }
            ui.add_space(8.0);
            add = btn(ui, tr("blocking_add"), Some(Icon::Add), nikgob_md3e::components::Style::Tonal, true).clicked();
        });
        if add {
            let (a, b) = if from <= to { (from, to) } else { (to, from) };
            if b < today {
                c.say(tr("settings_these_days_have_passed"));
                return;
            }
            cfg.time_off.push(TimeOff { from: a, to: b });
            self.off_from = None;
            self.off_to = None;
            // Today follows unless its day already runs (or the autolock holds it).
            let ok = if a > today || b < today {
                tr!("settings_time_off_saved", range = range_label(a, b))
            } else if !v.started && v.can.lighter_kind {
                tr("settings_time_off_from_today_today_is").to_string()
            } else {
                tr("settings_today_stays_as_it_is_time").to_string()
            };
            self.save(c, cfg, Some(ok));
        }
    }
}

/// The tile colours of a day type.
fn colors(ui: &Ui, k: DayKind) -> (Color32, Color32) {
    let s = Theme::get(ui.ctx()).scheme;
    match k {
        DayKind::Full => (s.primary_container, s.on_primary_container),
        DayKind::Light => (s.tertiary_container, s.on_tertiary_container),
        DayKind::Off => (s.surface_container_highest, s.on_surface_variant),
    }
}

/// − "13.11 · Fri" + : a day, not before `min`. `Some(new)` after a click.
fn date_step(ui: &mut Ui, salt: &str, d: NaiveDate, min: NaiveDate, label: &str) -> Option<NaiveDate> {
    let s = Theme::get(ui.ctx()).scheme;
    let mut out = None;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        if ui.add(IconButton::new(Icon::Remove).size(Size::Xs).style(Style::Tonal).enabled(d > min).id_salt(("cm-date-", salt)).tooltip(label)).clicked() {
            out = d.pred_opt();
        }
        let text = format!("{} · {}", short(d), weekday(d.weekday().num_days_from_monday() as usize));
        let r = ui.add_sized([96.0, 32.0], egui::Label::new(TypeRole::TitleSmall.style().rich(text, s.on_surface)));
        tip(&r, label);
        if ui.add(IconButton::new(Icon::Add).size(Size::Xs).style(Style::Tonal).id_salt(("cm-date+", salt)).tooltip(label)).clicked() {
            out = d.succ_opt();
        }
    });
    out.filter(|n| *n >= min)
}
