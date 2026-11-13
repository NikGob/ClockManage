//! "Отрезки": the segment types — name, minutes, the longest it may run, getting ready, an
//! alarm, open access. During the lock a type with access can only get shorter.

use clockmanage_core::config::{SegmentType, MAX_PREP_MIN, MAX_SEGMENT_MIN};
use clockmanage_core::i18n::tr;
use clockmanage_core::{tr, Config};
use egui::Ui;
use nikgob_md3e::components::{IconButton, Size, Style, TextField};
use nikgob_md3e::{Icon, Theme, TypeRole};

use super::{btn, info, section, small, stepper, switch, tip, Settings, Step};
use crate::app::Ctx;

/// The longest a name may be (the backend cuts it there too).
const NAME_MAX: usize = 24;

impl Settings {
    pub(super) fn segments(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, cfg: &mut Config) {
        let locked = c.snap.view.lock.base;
        let min = tr("overlay_min");
        section(ui, Some(tr("log_segments")), None, |ui| {
            let s = Theme::get(ui.ctx()).scheme;
            let count = cfg.segments.len();
            let mut change: Option<(usize, SegmentType)> = None;
            let mut remove = None;
            for (i, sg) in cfg.segments.iter().enumerate() {
                let mut t = sg.clone();
                let mut changed = false;
                ui.horizontal(|ui| {
                    ui.add(if sg.alarm { Icon::Alarm } else { Icon::Coffee }.widget(false, s.on_surface_variant, 24.0));
                    ui.add_space(4.0);
                    // The name saves when the field is left.
                    let key = format!("seg-name-{i}");
                    let buf = self.edits.entry(key.clone()).or_insert_with(|| sg.name.clone());
                    let focus = self.focus_seg == Some(i);
                    let out = TextField::new(buf, tr("settings_segment_name")).outlined().width(220.0).request_focus(focus).id_salt(("cm-seg-name", i)).show(ui);
                    if focus {
                        self.focus_seg = None;
                    }
                    if buf.chars().count() > NAME_MAX {
                        *buf = buf.chars().take(NAME_MAX).collect();
                    }
                    if out.submitted || out.response.lost_focus() {
                        let name = buf.trim().to_owned();
                        self.edits.remove(&key);
                        // Two types with one name would merge into one (and the other would vanish).
                        if cfg.segments.iter().enumerate().any(|(j, x)| j != i && x.name.to_lowercase() == name.to_lowercase()) {
                            c.say(tr!("settings_already_exists_pick_another_name", name = name));
                        } else if !name.is_empty() && name != sg.name {
                            t.name = name;
                            changed = true;
                        }
                    } else if !out.response.has_focus() {
                        *buf = sg.name.clone();
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let del = ui.add(IconButton::new(Icon::Delete).size(Size::S).enabled(count > 1).id_salt(("cm-seg-del", i)).tooltip(format!("{} {}", tr("plan_remove"), sg.name)));
                        if del.clicked() {
                            remove = Some(i);
                        }
                    });
                });
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(32.0);
                    let open = locked && sg.open_access;
                    // Minutes.
                    let ceil = if open { sg.minutes } else { u32::MAX };
                    if let Some(n) = stepper(ui, &format!("seg-min-{i}"), sg.minutes, &Step { min: 1, max: MAX_SEGMENT_MIN, step: 5, unit: min, ceil }) {
                        t.minutes = n;
                        changed = true;
                    }
                    ui.add_space(12.0);
                    // The longest it may run.
                    let r = ui.horizontal(|ui| {
                        small(ui, tr("settings_segment_up_to"));
                        let ceil = if open { sg.max() } else { u32::MAX };
                        stepper(ui, &format!("seg-max-{i}"), sg.max(), &Step { min: 5, max: MAX_SEGMENT_MIN, step: 5, unit: min, ceil })
                    });
                    tip(&r.response, tr("settings_the_longest_it_may_run"));
                    if let Some(n) = r.inner {
                        t.max_min = Some(n);
                        changed = true;
                    }
                    ui.add_space(12.0);
                    // Getting ready.
                    let r = ui.horizontal(|ui| {
                        small(ui, tr("settings_getting_ready"));
                        let ceil = if open { sg.prep() } else { u32::MAX };
                        stepper(ui, &format!("seg-prep-{i}"), sg.prep(), &Step { min: 0, max: MAX_PREP_MIN, step: 5, unit: min, ceil })
                    });
                    tip(&r.response, tr("settings_time_to_get_ready_before_the"));
                    if let Some(n) = r.inner {
                        t.prep_min = Some(n);
                        changed = true;
                    }
                    ui.add_space(12.0);
                    small(ui, tr("settings_alarm"));
                    if let Some(on) = switch(ui, &format!("seg-alarm-{i}"), sg.alarm, &format!("{}: {}", tr("settings_alarm"), sg.name), Some(tr("settings_the_end_is_a_loud_alarm")), true) {
                        t.alarm = on;
                        changed = true;
                    }
                    ui.add_space(12.0);
                    small(ui, tr("log_access"));
                    let label = format!("{}: {}", tr("settings_access_during"), sg.name);
                    if let Some(on) = switch(ui, &format!("seg-access-{i}"), sg.open_access, &label, Some(tr("settings_while_the_segment_runs_until_its")), !(locked && !sg.open_access)) {
                        t.open_access = on;
                        changed = true;
                    }
                });
                ui.add_space(8.0);
                if changed && change.is_none() {
                    change = Some((i, t));
                }
            }
            if let Some((i, t)) = change {
                cfg.segments[i] = t;
                self.save(c, cfg, None);
            }
            if let Some(i) = remove {
                cfg.segments.remove(i);
                self.edits.retain(|k, _| !k.starts_with("seg-name-"));
                self.save(c, cfg, None);
            }
            // A new type.
            let mut add = false;
            egui::Sides::new().shrink_left().wrap().height(48.0).show(
                ui,
                |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(TypeRole::BodyMedium.style().rich(tr("settings_lunch_a_nap_a_walk_non"), s.on_surface_variant));
                        info(ui, tr("settings_non_study_segments_with_a_countdown"));
                        ui.label(TypeRole::BodyMedium.style().rich(tr("settings_your_own_type_shower_10_min"), s.on_surface_variant));
                    });
                },
                |ui| add = btn(ui, tr("settings_add_type"), Some(Icon::Add), Style::Tonal, cfg.segments.len() < 10).clicked(),
            );
            if add {
                let base = tr("settings_custom");
                let mut name = base.to_owned();
                let mut n = 2;
                while cfg.segments.iter().any(|x| x.name.to_lowercase() == name.to_lowercase()) {
                    name = format!("{base} {n}");
                    n += 1;
                }
                cfg.segments.push(SegmentType { name, minutes: 15, alarm: false, open_access: false, prep_min: Some(0), max_min: Some(60) });
                self.focus_seg = Some(cfg.segments.len() - 1);
                self.save(c, cfg, None);
            }
        });
    }
}
