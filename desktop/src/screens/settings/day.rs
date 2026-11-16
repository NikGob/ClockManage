//! "Учебный день": the day end, a start at night, the autolock, the work parts and the breaks.
//! A later autolock (or off) takes the emergency phrase and starts the next day.

use clockmanage_backend::app;
use clockmanage_core::config::{DayKind, MAX_NIGHT_HOLD_SEC, MAX_NIGHT_UNTIL_MIN};
use clockmanage_core::i18n::tr;
use clockmanage_core::{tr, Config};
use egui::{pos2, vec2, Align, Context, CornerRadius, Frame, Id, Label, Layout, Margin, Rect, Response, Sense, Stroke, Ui};
use nikgob_md3e::components::{Dialog, Style};
use nikgob_md3e::{Icon, Theme, TypeRole};

use super::tz::utc_label;
use super::{btn, hm, item, row, section, sides, stepper, sub_row, switch, texts, time_field, Settings, Step};
use crate::app::Ctx;

impl Settings {
    pub(super) fn study_day(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, cfg: &mut Config) {
        let snap = c.snap;
        let v = &snap.view;
        let min = tr("overlay_min");
        section(ui, Some(tr("settings_study_day")), Some(tr("settings_when_the_lock_lifts_how_a")), |ui| {
            // The day end.
            let mut desc = format!("{} ({})", tr("settings_the_lock_lifts_at_this_time"), utc_label(cfg.tz_offset_min));
            if v.day_end_changed {
                desc += &format!(" · {} {}{}", tr("settings_today_until"), v.day_end, if v.day_end_next_day { tr("settings_night") } else { "" });
            }
            let mut end = None;
            row(ui, tr("dialog_day_end"), Some(tr("settings_when_the_lock_lifts_by_itself")), Some(&desc), |ui| {
                end = time_field(ui, &mut self.edits, "dayend", cfg.day_end_min, true);
            });
            if let Some(m) = end {
                cfg.day_end_min = m;
                self.save(c, cfg, None);
            }

            // A start at night takes a hold of the button.
            let ns = cfg.night_start.clone();
            let desc = if ns.enabled {
                tr!("app_night_start_until_hold", until = hm(ns.until_min), after = if ns.after_day_end { tr("app_night_start_and_after_the_day_end") } else { "" }, hold = ns.hold_sec)
            } else {
                tr("settings_one_click_starts_the_day_any").to_string()
            };
            let mut flip = None;
            row(ui, tr("settings_start_at_night"), Some(tr("settings_at_night_start_day_works_only")), Some(&desc), |ui| {
                flip = switch(ui, "night", ns.enabled, tr("settings_start_at_night"), Some(tr("settings_at_night_start_day_works_only")), true);
            });
            if let Some(on) = flip {
                cfg.night_start.enabled = on;
                self.save(c, cfg, None);
            }
            if ns.enabled {
                let mut until = None;
                sub_row(ui, tr("settings_night_lasts_until"), None, |ui| {
                    until = time_field(ui, &mut self.edits, "nightuntil", ns.until_min, true);
                });
                // The backend caps the night at 12:00.
                if let Some(m) = until.map(|m| m.min(MAX_NIGHT_UNTIL_MIN)).filter(|m| *m != ns.until_min) {
                    cfg.night_start.until_min = m;
                    self.save(c, cfg, None);
                }
                let mut after = None;
                sub_row(ui, tr("settings_after_the_day_end_too"), None, |ui| {
                    after = switch(ui, "night-after", ns.after_day_end, tr("settings_after_the_day_end_too"), None, true);
                });
                if let Some(on) = after {
                    cfg.night_start.after_day_end = on;
                    self.save(c, cfg, None);
                }
                let mut hold = None;
                sub_row(ui, tr("settings_hold_to_start"), None, |ui| {
                    hold = stepper(ui, "night-hold", ns.hold_sec, &Step { min: 1, max: MAX_NIGHT_HOLD_SEC, step: 1, unit: tr("settings_s"), ceil: u32::MAX });
                });
                if let Some(n) = hold {
                    cfg.night_start.hold_sec = n;
                    self.save(c, cfg, None);
                }
            }

            // The autolock of the Full and Light days.
            row(ui, tr("settings_autolock_before_the_start"), Some(tr("settings_sites_apps_and_the_phone_are")), Some(tr("settings_if_the_day_hasnt_started_by")), |_| {});
            for k in [DayKind::Full, DayKind::Light] {
                self.autolock_row(ui, c, cfg, k);
            }

            // Work parts and breaks.
            let mut work = None;
            row(ui, tr("settings_work_part"), Some(tr("settings_a_block_is_cut_into_parts")), Some(tr("settings_work_part_example")), |ui| {
                work = stepper(ui, "work", cfg.timing.work_segment_min, &Step { min: 5, max: 240, step: 5, unit: min, ceil: u32::MAX });
            });
            if let Some(n) = work {
                cfg.timing.work_segment_min = n;
                self.save(c, cfg, None);
            }
            let mut short = None;
            let parts_desc = if cfg.break_access && cfg.break_access_parts { tr("settings_between_the_parts_blocked_things_open") } else { tr("settings_between_the_parts_of_one_block") };
            row(ui, tr("settings_break_between_parts"), Some(tr("settings_rest_between_the_parts_of_one")), Some(parts_desc), |ui| {
                short = stepper(ui, "short", cfg.timing.short_break_min, &Step { min: 1, max: 120, step: 5, unit: min, ceil: u32::MAX });
            });
            if let Some(n) = short {
                cfg.timing.short_break_min = n;
                self.save(c, cfg, None);
            }
            let between_desc = if cfg.break_access { tr("settings_after_a_closed_block_blocked_things_open") } else { tr("settings_after_a_closed_block_blocked_things_stay") };
            let mut between = None;
            row(ui, tr("view_break_between_blocks"), Some(tr("settings_rest_after_a_closed_block_before")), Some(between_desc), |ui| {
                between = stepper(ui, "between", cfg.timing.between_blocks_min, &Step { min: 1, max: 180, step: 5, unit: min, ceil: u32::MAX });
            });
            if let Some(n) = between {
                cfg.timing.between_blocks_min = n;
                self.save(c, cfg, None);
            }
        });
    }

    /// One profile's autolock: its time, the switch and a later one waiting for the next day.
    fn autolock_row(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, cfg: &mut Config, k: DayKind) {
        let p = cfg.profile(k).clone();
        let label = format!("{}: {}", tr("settings_autolock_before_the_start"), k.label());
        let mut time = None;
        let mut flip = None;
        let mut cancel = false;
        item(ui, true, |ui| {
            sides(
                ui,
                None,
                |ui| {
                    texts(ui, k.label(), None, (!p.block).then(|| tr("settings_no_lock_on_such_a_day")), true);
                    // A later one (or off) typed in with the phrase waits for the next day.
                    if let Some(next) = &p.autolock_next {
                        let s = Theme::get(ui.ctx()).scheme;
                        ui.horizontal_wrapped(|ui| {
                            ui.set_row_height(40.0);
                            let t = match next.min {
                                None => tr("settings_from_the_next_day_off").to_string(),
                                Some(m) => tr!("settings_from_the_next_day_time", time = hm(m)),
                            };
                            ui.label(TypeRole::BodyMedium.style().rich(t, s.on_surface_variant));
                            let r = btn(ui, tr("ui_cancel"), None, Style::Text, true);
                            super::tip(&r, tr("settings_cancel_the_change_for_the_next"));
                            cancel = r.clicked();
                        });
                    }
                },
                |ui| {
                    flip = switch(ui, &format!("autolock-{}", k.key()), p.autolock, &label, Some(tr("settings_sites_apps_and_the_phone_are")), true);
                    if p.autolock {
                        time = time_field(ui, &mut self.edits, &format!("autolock-{}", k.key()), p.autolock_min, true);
                    }
                },
            );
        });
        if cancel {
            c.run_say(move |s| {
                app::autolock_cancel(s, k)?;
                Ok(tr("settings_the_change_for_the_next_day").into())
            });
        }
        match flip {
            // Turning it off takes the phrase and waits for the next day.
            Some(false) => self.autolock.open(cfg, k, None),
            Some(true) => {
                cfg.profiles.get_mut(k).autolock = true;
                self.save(c, cfg, None);
            }
            None => {}
        }
        if let Some(m) = time {
            // Later takes the phrase and waits for the next day; earlier saves at once.
            if m > p.autolock_min {
                self.autolock.open(cfg, k, Some(m));
            } else {
                cfg.profiles.get_mut(k).autolock_min = m;
                self.save(c, cfg, None);
            }
        }
    }
}

/// The autolock of a profile later, or off (`min` `None`): the emergency phrase typed by hand,
/// from the next day.
#[derive(Default)]
pub struct AutolockLater {
    open: Option<(DayKind, Option<u32>, String, String)>,
    typed: String,
    /// The phrase field takes the focus once, when the dialog opens.
    focus: bool,
}

impl AutolockLater {
    fn open(&mut self, cfg: &Config, k: DayKind, min: Option<u32>) {
        if self.open.is_some() {
            return;
        }
        let from = hm(cfg.profile(k).autolock_min);
        let to = min.map_or_else(|| tr("dialog_autolock_off").to_string(), hm);
        self.open = Some((k, min, from, to));
        self.typed.clear();
        self.focus = true;
    }

    pub(super) fn show(&mut self, ctx: &Context, c: &Ctx<'_>, cfg: &Config) {
        let Some((k, min, from, to)) = self.open.clone() else { return };
        let phrase = cfg.emergency_phrase.clone();
        let norm = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
        let target: Vec<char> = norm(&phrase).chars().collect();
        let typed: Vec<char> = norm(&self.typed).chars().collect();
        let same = typed.iter().zip(&target).take_while(|(a, b)| a == b).count();
        let matches = typed == target;
        let mistake = same < typed.len();
        let mut counter = format!("{same} {} {}", tr("dialog_of"), target.len());
        if mistake {
            counter += &format!("{}{}", tr("dialog_mistake_at_character"), same + 1);
        }
        let mut open = true;
        let mut pasted = false;
        let (mut cancel, mut change) = (false, false);
        Dialog::new("cm-autolock-later", tr("dialog_a_later_autolock")).max_width(560.0).show_with(ctx, &mut open, |ui| {
            let s = Theme::get(ui.ctx()).scheme;
            ui.add_space(16.0);
            ui.add(Label::new(TypeRole::BodyMedium.style().rich(tr!("dialog_profile_autolock_from_to", profile = k.label(), from = from, to = to), s.on_surface)).wrap());
            ui.add_space(16.0);
            ui.label(TypeRole::LabelMedium.style().rich(tr("dialog_type_the_phrase_by_hand_character"), s.on_surface_variant));
            ui.add_space(8.0);
            Frame::new().fill(s.surface_container_highest).corner_radius(12).inner_margin(Margin::symmetric(16, 12)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(Label::new(TypeRole::BodyLarge.style().rich(&phrase, s.on_surface)).wrap().selectable(false));
            });
            ui.add_space(16.0);
            ui.label(TypeRole::LabelMedium.emphasized().rich(tr("dialog_phrase"), if mistake { s.error } else { s.on_surface_variant }));
            ui.add_space(4.0);
            // No shortcuts: pasting is off.
            pasted = ui.input_mut(|i| {
                let n = i.events.len();
                i.events.retain(|e| !matches!(e, egui::Event::Paste(_)));
                n != i.events.len()
            });
            // The field takes the focus once the dialog can have it (not while it fades in).
            let id = Id::new("cm-autolock-phrase");
            if self.focus {
                if ui.memory(|m| m.has_focus(id)) {
                    self.focus = false;
                } else {
                    ui.memory_mut(|m| m.request_focus(id));
                }
            }
            phrase_field(ui, id, &mut self.typed, mistake);
            ui.add_space(4.0);
            ui.label(TypeRole::LabelMedium.emphasized().rich(counter, if mistake { s.error } else { s.on_surface_variant }));
            ui.add_space(24.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                change = danger_button(ui, tr("dialog_change_from_the_next_day"), Icon::Schedule, matches).clicked() && matches;
                cancel = btn(ui, tr("ui_cancel"), None, Style::Text, true).clicked();
            });
        });
        if pasted {
            c.say(tr("dialog_pasting_is_off_type_it_by"));
        }
        if change {
            let typed = self.typed.clone();
            c.run_say(move |s| {
                app::autolock_later(s, k, min, typed)?;
                Ok(tr("settings_the_autolock_changes_from_the_next").into())
            });
        }
        if !open || cancel || change {
            // Cancelled, the screen shows today's autolock again.
            self.open = None;
            self.typed.clear();
        }
    }
}

/// The phrase typed by hand: an outlined field of three lines, red on a mistake.
fn phrase_field(ui: &mut Ui, id: Id, buf: &mut String, mistake: bool) {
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
    let out = Frame::new().stroke(Stroke::new(w, color)).corner_radius(4).inner_margin(Margin::symmetric(14, 10)).show(ui, |ui| {
        ui.add(
            egui::TextEdit::multiline(buf)
                .id(id)
                .frame(Frame::NONE)
                .margin(Margin::ZERO)
                .font(TypeRole::BodyLarge.font_id())
                .text_color(s.on_surface)
                .desired_rows(3)
                .desired_width(f32::INFINITY),
        )
    });
    // A click on the frame's padding goes to the text too.
    if ui.interact(out.response.rect, id.with("frame"), Sense::click()).clicked() {
        ui.memory_mut(|m| m.request_focus(id));
    }
}

/// A filled button in the error colour (the web's `.btn.filled.danger`): a change that weakens
/// the lock.
fn danger_button(ui: &mut Ui, label: &str, icon: Icon, enabled: bool) -> Response {
    let s = Theme::get(ui.ctx()).scheme;
    // The colour comes with the painting: it depends on the state.
    let g = super::galley(ui, label, TypeRole::LabelLarge.emphasized(), egui::Color32::PLACEHOLDER);
    let size = vec2(16.0 + 20.0 + 8.0 + g.size().x + 24.0, 40.0);
    let (rect, r) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    let (fill, fg) = if enabled { (s.error, s.on_error) } else { (s.on_surface.gamma_multiply(0.12), s.on_surface.gamma_multiply(0.38)) };
    let radius = CornerRadius::same(if enabled && r.is_pointer_button_down_on() { 12 } else { 20 });
    ui.painter().rect_filled(rect, radius, fill);
    if enabled && r.hovered() {
        ui.painter().rect_filled(rect, radius, fg.gamma_multiply(if r.is_pointer_button_down_on() { 0.1 } else { 0.08 }));
    }
    icon.widget(false, fg, 20.0).paint_at(ui, Rect::from_min_size(pos2(rect.left() + 16.0, rect.center().y - 10.0), vec2(20.0, 20.0)));
    ui.painter().galley(pos2(rect.left() + 44.0, rect.center().y - g.size().y / 2.0), g, fg);
    if enabled {
        r.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        r
    }
}
