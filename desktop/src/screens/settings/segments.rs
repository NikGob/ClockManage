//! "Отрезки": the segment types — name, minutes, the longest it may run, getting ready, an
//! alarm, open access. During the lock a type with access can only get shorter.

use clockmanage_core::config::{SegmentType, MAX_PREP_MIN, MAX_SEGMENT_MIN};
use clockmanage_core::i18n::tr;
use clockmanage_core::{tr, Config};
use egui::{vec2, Frame, Id, Label, Margin, Response, Sense, Stroke, Ui, Vec2};
use nikgob_md3e::components::{IconButton, Size, Style};
use nikgob_md3e::{Icon, Theme, TypeRole};

use super::{btn, info_inline, item, labelled, pill_size, section, sides, sides_min, stepper, switch, tip, Badge, Settings, Step, GAP, STEP_VALUE_W};
use crate::app::Ctx;

/// The longest a name may be (the backend cuts it there too).
const NAME_MAX: usize = 24;

/// A switch in the row of steppers: as high as they are, so the labels line up.
const SWITCH_IN_ROW: Vec2 = vec2(52.0, 40.0);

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
                item(ui, false, |ui| {
                    // The name (saved when the field is left) and the delete button.
                    let badge = Badge::soft(ui, if sg.alarm { Icon::Alarm } else { Icon::Coffee });
                    // The delete button stays on the name's line even in a narrow window.
                    sides_min(
                        ui,
                        Some(badge),
                        80.0,
                        |ui| {
                            let key = format!("seg-name-{i}");
                            let buf = self.edits.entry(key.clone()).or_insert_with(|| sg.name.clone());
                            let id = Id::new(("cm-seg-name", i));
                            if self.focus_seg == Some(i) {
                                self.focus_seg = None;
                                ui.memory_mut(|m| m.request_focus(id));
                                // The whole default name, ready to be typed over.
                                let mut state = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
                                let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(buf.chars().count()));
                                state.cursor.set_char_range(Some(all));
                                state.store(ui.ctx(), id);
                            }
                            let r = name_field(ui, id, buf);
                            if buf.chars().count() > NAME_MAX {
                                *buf = buf.chars().take(NAME_MAX).collect();
                            }
                            if r.lost_focus() {
                                let name = buf.trim().to_owned();
                                self.edits.remove(&key);
                                // Two types with one name would merge into one (and the other would vanish).
                                if cfg.segments.iter().enumerate().any(|(j, x)| j != i && x.name.to_lowercase() == name.to_lowercase()) {
                                    c.say(tr!("settings_already_exists_pick_another_name", name = name));
                                } else if !name.is_empty() && name != sg.name {
                                    t.name = name;
                                    changed = true;
                                }
                            } else if !r.has_focus() {
                                *buf = sg.name.clone();
                            }
                        },
                        |ui| {
                            let del = ui.add(IconButton::new(Icon::Delete).size(Size::S).enabled(count > 1).id_salt(("cm-seg-del", i)).tooltip(format!("{} {}", tr("plan_remove"), sg.name)));
                            if del.clicked() && count > 1 {
                                remove = Some(i);
                            }
                        },
                    );
                    // Its numbers and switches, under the name.
                    ui.add_space(12.0);
                    // Under the name; a narrow window gives them the whole width.
                    let indent = if ui.available_width() > 480.0 { 56 } else { 0 };
                    Frame::new().inner_margin(Margin { left: indent, ..Margin::ZERO }).show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(GAP, 12.0);
                            ui.set_row_height(60.0);
                            let open = locked && sg.open_access;
                            let step = pill_size(STEP_VALUE_W);
                            // Minutes.
                            let ceil = if open { sg.minutes } else { u32::MAX };
                            let (n, _) = labelled(ui, tr("settings_minutes"), step, |ui| stepper(ui, &format!("seg-min-{i}"), sg.minutes, &Step { min: 1, max: MAX_SEGMENT_MIN, step: 5, unit: min, ceil }));
                            if let Some(n) = n {
                                t.minutes = n;
                                changed = true;
                            }
                            // The longest it may run.
                            let ceil = if open { sg.max() } else { u32::MAX };
                            let (n, label) = labelled(ui, tr("settings_segment_up_to"), step, |ui| stepper(ui, &format!("seg-max-{i}"), sg.max(), &Step { min: 5, max: MAX_SEGMENT_MIN, step: 5, unit: min, ceil }));
                            tip(&label, tr("settings_the_longest_it_may_run"));
                            if let Some(n) = n {
                                t.max_min = Some(n);
                                changed = true;
                            }
                            // Getting ready.
                            let ceil = if open { sg.prep() } else { u32::MAX };
                            let (n, label) = labelled(ui, tr("settings_getting_ready"), step, |ui| stepper(ui, &format!("seg-prep-{i}"), sg.prep(), &Step { min: 0, max: MAX_PREP_MIN, step: 5, unit: min, ceil }));
                            tip(&label, tr("settings_time_to_get_ready_before_the"));
                            if let Some(n) = n {
                                t.prep_min = Some(n);
                                changed = true;
                            }
                            let (on, _) = labelled(ui, tr("settings_alarm"), SWITCH_IN_ROW, |ui| switch(ui, &format!("seg-alarm-{i}"), sg.alarm, &format!("{}: {}", tr("settings_alarm"), sg.name), Some(tr("settings_the_end_is_a_loud_alarm")), true));
                            if let Some(on) = on {
                                t.alarm = on;
                                changed = true;
                            }
                            let label = format!("{}: {}", tr("settings_access_during"), sg.name);
                            let (on, _) = labelled(ui, tr("log_access"), SWITCH_IN_ROW, |ui| switch(ui, &format!("seg-access-{i}"), sg.open_access, &label, Some(tr("settings_while_the_segment_runs_until_its")), !(locked && !sg.open_access)));
                            if let Some(on) = on {
                                t.open_access = on;
                                changed = true;
                            }
                        });
                    });
                });
                if changed && change.is_none() {
                    change = Some((i, t));
                }
            }
            if let Some((i, t)) = change {
                cfg.segments[i] = t;
                self.save(c, cfg, None);
            }
            if let Some(i) = remove
                && cfg.segments.len() > 1
                && i < cfg.segments.len()
            {
                cfg.segments.remove(i);
                self.edits.retain(|k, _| !k.starts_with("seg-name-"));
                self.save(c, cfg, None);
            }
            // A new type.
            let mut add = false;
            let can_add = cfg.segments.len() < 10;
            item(ui, false, |ui| {
                sides(
                    ui,
                    None,
                    |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            ui.add(Label::new(TypeRole::BodyMedium.style().rich(tr("settings_lunch_a_nap_a_walk_non"), s.on_surface_variant)).wrap());
                            ui.add_space(4.0);
                            info_inline(ui, tr("settings_non_study_segments_with_a_countdown"));
                            ui.add(Label::new(TypeRole::BodyMedium.style().rich(tr("settings_your_own_type_shower_10_min"), s.on_surface_variant)).wrap());
                        });
                    },
                    |ui| add = btn(ui, tr("settings_add_type"), Some(Icon::Add), Style::Tonal, can_add).clicked() && can_add,
                );
            });
            if add && cfg.segments.len() < 10 {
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

/// A type's name: plain text that shows a line under it on hover and while typed into (the
/// web's `.seg-name`).
fn name_field(ui: &mut Ui, id: Id, buf: &mut String) -> Response {
    let s = Theme::get(ui.ctx()).scheme;
    let w = ui.available_width().min(360.0);
    let (rect, frame) = ui.allocate_exact_size(vec2(w, 32.0), Sense::click());
    let frame = frame.on_hover_cursor(egui::CursorIcon::Text);
    if frame.clicked() {
        ui.memory_mut(|m| m.request_focus(id));
    }
    let focused = ui.memory(|m| m.has_focus(id));
    let mut c = ui.new_child(egui::UiBuilder::new().id_salt(id).max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
    let r = c.add(egui::TextEdit::singleline(buf).id(id).frame(Frame::NONE).margin(Margin::ZERO).font(TypeRole::BodyLarge.font_id()).text_color(s.on_surface).desired_width(w));
    let line = if focused {
        Some(Stroke::new(2.0, s.primary))
    } else if frame.hovered() || r.hovered() {
        Some(Stroke::new(1.0, s.outline))
    } else {
        None
    };
    if let Some(st) = line {
        ui.painter().hline(rect.x_range(), rect.bottom() - st.width / 2.0, st);
    }
    r
}
