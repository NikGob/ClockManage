//! The time zone at the top, then the week: the type of each weekday, the three profiles and
//! the time off.

use clockmanage_core::chrono::{Datelike, Days, NaiveDate};
use clockmanage_core::config::{DayKind, TimeOff};
use clockmanage_core::i18n::tr;
use clockmanage_core::tr;
use egui::{pos2, vec2, Color32, CornerRadius, Label, Rect, Sense, Stroke, Ui};
use nikgob_md3e::components::{anim, InputChip, Menu, MenuItem, Style};
use nikgob_md3e::{ColorScheme, Icon, Theme, TypeRole};

use super::{btn, galley, info, item, labelled, pill, section, sides, switch, texts, tint, tip, tz, Badge, Settings, SWITCH};
use crate::app::Ctx;
use crate::screens::Route;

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

/// How a kind of day looks: on a weekday tile, in the legend and on its profile's badge.
struct Look {
    /// The tile's fill (none for a day off: it is outlined).
    fill: Option<Color32>,
    /// The weekday's name, the kind's name and the icon.
    name: Color32,
    kind: Color32,
    icon: Color32,
    /// The legend's dot.
    dot: Color32,
}

fn look(s: &ColorScheme, k: DayKind) -> Look {
    match k {
        DayKind::Full => Look { fill: Some(tint(s, true)), name: s.on_surface, kind: s.on_surface, icon: s.primary, dot: s.primary },
        DayKind::Light => Look { fill: Some(tint(s, false)), name: s.on_surface_variant, kind: s.on_surface_variant, icon: s.on_surface_variant, dot: tint(s, true) },
        DayKind::Off => Look { fill: None, name: s.on_surface, kind: s.on_surface_variant, icon: s.on_surface_variant, dot: Color32::TRANSPARENT },
    }
}

/// A profile's badge: tinted as its tiles.
fn profile_badge(s: &ColorScheme, k: DayKind) -> Badge {
    let icon = kind_icon(k);
    match k {
        DayKind::Full => Badge { icon, fill: tint(s, true), fg: s.primary },
        DayKind::Light => Badge { icon, fill: tint(s, false), fg: s.on_surface_variant },
        DayKind::Off => Badge { icon, fill: s.surface_container_highest, fg: s.on_surface_variant },
    }
}

impl Settings {
    pub(super) fn week(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, cfg: &mut clockmanage_core::Config) {
        let snap = c.snap;
        let v = &snap.view;
        let locked = v.lock.base;
        // The time zone: only outside the lock.
        section(ui, None, None, |ui| {
            let live_off = snap.meta.tz_offset_min;
            let desc = if cfg.tz.is_some() { tr("tz_auto_dst") } else { tr("tz_fixed_offset_note") };
            let mut open_picker = false;
            item(ui, false, |ui| {
                if locked {
                    ui.multiply_opacity(0.6);
                }
                sides(
                    ui,
                    None,
                    |ui| texts(ui, tr("settings_time_zone"), Some(tip_tz()), Some(desc), false),
                    |ui| open_picker = tz::trigger(ui, cfg.tz.as_deref(), live_off, !locked),
                );
            });
            if open_picker {
                self.tz_picker.open();
            }
        });

        section(ui, Some(tr("log_week")), None, |ui| {
            item(ui, false, |ui| self.week_tiles(ui, c, cfg, locked));
            self.profiles(ui, c, cfg);
            self.time_off(ui, c, cfg);
        });
    }

    fn week_tiles(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, cfg: &mut clockmanage_core::Config, locked: bool) {
        let s = Theme::get(ui.ctx()).scheme;
        let snap = c.snap;
        let v = &snap.view;
        let gap = 8.0;
        let w = ((ui.available_width() - gap * 6.0) / 7.0).max(30.0);
        let mut picked: Option<(usize, DayKind)> = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for i in 0..7 {
                let k = cfg.week[i];
                let today = i == v.weekday;
                let lk = look(&s, k);
                let (slot, r) = ui.allocate_exact_size(vec2(w, 86.0), Sense::click());
                let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
                // A press sinks the tile a little (fast spatial spring); a new kind fades its colour in.
                let motion = Theme::get(ui.ctx()).motion;
                let id = ui.id().with(("cm-day-tile", i));
                let press = anim::fraction(ui.ctx(), id.with("press"), if r.is_pointer_button_down_on() { 1.0 } else { 0.0 }, motion.fast_spatial);
                let rect = Rect::from_center_size(slot.center(), slot.size() * (1.0 - 0.06 * press));
                let fill = anim::color(ui.ctx(), id.with("fill"), lk.fill.unwrap_or(Color32::TRANSPARENT), motion.default_effects);
                let p = ui.painter();
                let radius = CornerRadius::same(16);
                p.rect_filled(rect, radius, fill);
                if lk.fill.is_none() {
                    p.rect_stroke(rect, radius, Stroke::new(1.0, s.outline_variant), egui::StrokeKind::Inside);
                }
                if r.hovered() {
                    p.rect_filled(rect, radius, lk.name.gamma_multiply(if r.is_pointer_button_down_on() { 0.1 } else { 0.08 }));
                }
                if today {
                    p.rect_stroke(rect.expand(2.0), CornerRadius::same(18), Stroke::new(2.0, s.primary), egui::StrokeKind::Outside);
                }
                let g = galley(ui, weekday(i), TypeRole::TitleSmall.emphasized(), lk.name);
                p.galley(pos2(rect.center().x - g.size().x / 2.0, rect.top() + 12.0), g, lk.name);
                kind_icon(k).widget(false, lk.icon, 20.0).paint_at(ui, Rect::from_center_size(pos2(rect.center().x, rect.top() + 46.0), vec2(20.0, 20.0)));
                // The kind's name, cut short on a narrow tile.
                let mut job = egui::text::LayoutJob::single_section(k.label().to_owned(), TypeRole::BodySmall.style().text_format(lk.kind));
                job.wrap = egui::text::TextWrapping::truncate_at_width(w - 6.0);
                let g = ui.painter().layout_job(job);
                ui.painter().galley(pos2(rect.center().x - g.size().x / 2.0, rect.top() + 68.0 - g.size().y / 2.0), g, lk.kind);
                // The day's type: a menu of the three, each with its plan.
                let mut menu = Menu::new(("cm-week-kind", i));
                let title = weekday_full(i);
                let mut cs = title.chars();
                let title = cs.next().map(|f| f.to_uppercase().collect::<String>() + cs.as_str()).unwrap_or_default();
                menu = menu.group_label(title);
                for kk in DayKind::ALL {
                    let p = cfg.profile(kk);
                    let sub = crate::screens::plan::summary(&p.plan) + if p.block { "" } else { tr("log_no_lock") };
                    menu = menu.item(MenuItem::new(kk.label()).sub(sub).icon(kind_icon(kk)).selected(kk == k));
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
        ui.add_space(16.0);
        // The legend, and what a click does (at the end of the line when it fits).
        let hint = if locked { tr("settings_today_is_running_changes_apply_to") } else { tr("settings_click_a_day_to_pick_its") };
        let names: Vec<_> = DayKind::ALL.iter().map(|k| galley(ui, k.label(), TypeRole::BodySmall.style(), s.on_surface_variant)).collect();
        let hint_g = galley(ui, hint, TypeRole::BodySmall.style(), s.on_surface_variant);
        let legend_w: f32 = names.iter().map(|g| 10.0 + 6.0 + g.size().x).sum::<f32>() + 16.0 * 2.0;
        let one_line = legend_w + 24.0 + hint_g.size().x <= ui.available_width();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            for (k, name) in DayKind::ALL.into_iter().zip(names) {
                let lk = look(&s, k);
                let (r, _) = ui.allocate_exact_size(vec2(16.0 + name.size().x, 16.0), Sense::hover());
                let dot = pos2(r.left() + 5.0, r.center().y);
                if k == DayKind::Off {
                    ui.painter().circle_stroke(dot, 4.5, Stroke::new(1.0, s.outline));
                } else {
                    ui.painter().circle_filled(dot, 5.0, lk.dot);
                }
                ui.painter().galley(pos2(r.left() + 16.0, r.center().y - name.size().y / 2.0), name, s.on_surface_variant);
            }
            if one_line {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.add(Label::new(hint_g)));
            }
        });
        if !one_line {
            ui.add_space(8.0);
            ui.add(Label::new(TypeRole::BodySmall.style().rich(hint, s.on_surface_variant)).wrap());
        }
    }

    /// The three profiles: each one's plan and whether such a day locks.
    fn profiles(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, cfg: &mut clockmanage_core::Config) {
        let s = Theme::get(ui.ctx()).scheme;
        for k in DayKind::ALL {
            let p = cfg.profile(k).clone();
            let summary = crate::screens::plan::summary(&p.plan);
            let mut flip = None;
            let mut plan = false;
            item(ui, false, |ui| {
                sides(
                    ui,
                    Some(profile_badge(&s, k)),
                    |ui| {
                        ui.label(TypeRole::BodyLarge.style().rich(k.label(), s.on_surface));
                        let r = ui.add(Label::new(TypeRole::BodyMedium.style().rich(&summary, s.on_surface_variant)).truncate().sense(Sense::hover()));
                        let full = galley(ui, &summary, TypeRole::BodyMedium.style(), s.on_surface_variant).size().x;
                        if full > r.rect.width() + 1.0 {
                            tip(&r, &summary);
                        }
                    },
                    |ui| {
                        flip = labelled(ui, tr("day_block"), SWITCH, |ui| switch(ui, &format!("block-{}", k.key()), p.block, &format!("{}: {}", tr("settings_lock"), k.label()), Some(tr("settings_on_such_a_day_start_day")), true)).0;
                        let r = btn(ui, tr("main_plan"), Some(Icon::Edit), Style::Text, true);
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
        item(ui, false, |ui| {
            sides(
                ui,
                Some(Badge::soft(ui, Icon::Weekend)),
                |ui| {
                    let r = ui.label(TypeRole::BodyLarge.style().rich(tr("settings_time_off"), s.on_surface));
                    info(ui, r.rect, tr("settings_every_day_of_time_off_is"));
                    if now.is_empty() {
                        ui.label(TypeRole::BodyMedium.style().rich(tr("settings_pick_days_to_rest_from_study"), s.on_surface_variant));
                    } else {
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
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
                },
                |_| {},
            );
        });
        if let Some(t) = drop {
            cfg.time_off.retain(|x| x.from != t.from);
            self.save(c, cfg, Some(tr!("settings_time_off_taken_out", range = range_label(t.from, t.to))));
        }
        // The dates typed for new time off stay until they are added.
        let from = self.off_from.filter(|d| *d >= today).unwrap_or(today);
        let to = self.off_to.filter(|d| *d >= from).unwrap_or_else(|| from.checked_add_days(Days::new(6)).unwrap_or(from));
        let mut add = false;
        let (mut new_from, mut new_to) = (None, None);
        item(ui, true, |ui| {
            sides(
                ui,
                None,
                |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.set_row_height(40.0);
                        ui.spacing_mut().item_spacing = vec2(12.0, 8.0);
                        ui.label(TypeRole::BodyMedium.style().rich(tr("settings_from"), s.on_surface_variant));
                        new_from = date_step(ui, "from", from, today, tr("settings_first_day_of_time_off"));
                        ui.label(TypeRole::BodyMedium.style().rich(tr("settings_to"), s.on_surface_variant));
                        new_to = date_step(ui, "to", to, from, tr("settings_last_day_of_time_off"));
                    });
                },
                |ui| add = btn(ui, tr("blocking_add"), Some(Icon::Add), Style::Tonal, true).clicked(),
            );
        });
        if let Some(d) = new_from {
            self.off_from = Some(d);
            // The last day follows the first: never before it.
            if self.off_to.is_some_and(|t| t < d) || self.off_to.is_none() && to < d {
                self.off_to = Some(d);
            }
        }
        if let Some(d) = new_to {
            self.off_to = Some(d);
        }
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

/// − "13.11 · Fri" + : a day, not before `min`. `Some(new)` after a click.
fn date_step(ui: &mut Ui, salt: &str, d: NaiveDate, min: NaiveDate, label: &str) -> Option<NaiveDate> {
    let text = format!("{} · {}", short(d), weekday(d.weekday().num_days_from_monday() as usize));
    let (down, up) = pill(ui, &format!("date-{salt}"), &text, "", 96.0, (d > min, label.to_owned()), (true, label.to_owned()));
    let out = if down {
        d.pred_opt()
    } else if up {
        d.succ_opt()
    } else {
        None
    };
    out.filter(|n| *n >= min)
}
