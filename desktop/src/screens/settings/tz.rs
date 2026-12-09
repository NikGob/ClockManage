//! The time zone: friendly IANA + UTC formatting, a searchable IANA + fixed-UTC picker dialog,
//! and the first-start dialog.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use clockmanage_backend::{app, system};
use clockmanage_core::clock::{self, TzSpec};
use clockmanage_core::i18n::tr;
use clockmanage_core::tr;
use egui::{Align, CornerRadius, Frame, Key, Layout, Margin, ScrollArea, Sense, Stroke, Ui, pos2, vec2};
use nikgob_md3e::components::{Button, Dialog, SearchBar, Size, Style};
use nikgob_md3e::{Icon, Theme, TypeRole};

use crate::app::Ctx;

/// "UTC+03:00" for an offset in minutes.
pub fn utc_label(min: i32) -> String {
    let a = min.unsigned_abs();
    format!("UTC{}{:02}:{:02}", if min < 0 { '−' } else { '+' }, a / 60, a % 60)
}

/// Friendly label: "Europe/Bratislava · UTC+01:00" or "UTC+03:00".
pub fn tz_label(iana: Option<&str>, offset_min: i32) -> String {
    match iana {
        Some(name) if !name.is_empty() => format!("{name} · {}", utc_label(offset_min)),
        _ => utc_label(offset_min),
    }
}

/// Curated popular IANA zones shown before typing a search query.
const POPULAR: [&str; 18] = [
    "Europe/Bratislava",
    "Europe/Moscow",
    "Europe/Kyiv",
    "Europe/Minsk",
    "Europe/Warsaw",
    "Europe/Prague",
    "Europe/Berlin",
    "Europe/London",
    "Europe/Istanbul",
    "Asia/Almaty",
    "Asia/Tbilisi",
    "Asia/Dubai",
    "Asia/Tokyo",
    "Asia/Singapore",
    "America/New_York",
    "America/Chicago",
    "America/Los_Angeles",
    "Australia/Sydney",
];

/// Every half hour from UTC−12 to UTC+14, and `cur` (an odd one like +05:45).
fn offsets(cur: i32) -> Vec<i32> {
    let mut v: Vec<i32> = (0..=(840 + 720) / 30).map(|i| -720 + i * 30).collect();
    if !v.contains(&cur) {
        v.push(cur);
        v.sort_unstable();
    }
    v
}

/// Choice returned by the searchable time zone picker: `(iana_name, offset_min)`.
pub type TzChoice = (Option<String>, i32);

/// Compact field button in Settings → Week that shows the active zone and opens [`TzPicker`].
pub fn trigger(ui: &mut Ui, iana: Option<&str>, offset_min: i32, enabled: bool) -> bool {
    let s = Theme::get(ui.ctx()).scheme;
    let label = tz_label(iana, offset_min);
    let g = ui.painter().layout_no_wrap(label.clone(), TypeRole::BodyMedium.font_id(), s.on_surface);
    let w = (g.size().x + 48.0).clamp(152.0, 290.0);
    let (rect, b) = ui.allocate_exact_size(vec2(w, 40.0), if enabled { Sense::click() } else { Sense::hover() });
    let b = if enabled { b.on_hover_cursor(egui::CursorIcon::PointingHand) } else { b };
    let p = ui.painter();
    let stroke = if !enabled {
        Stroke::new(1.0, s.on_surface.gamma_multiply(0.12))
    } else if b.hovered() {
        Stroke::new(1.0, s.on_surface)
    } else {
        Stroke::new(1.0, s.outline)
    };
    p.rect_stroke(rect, CornerRadius::same(8), stroke, egui::StrokeKind::Inside);
    let fg = if enabled { s.on_surface } else { s.on_surface.gamma_multiply(0.38) };
    let mut job = egui::text::LayoutJob::single_section(label, TypeRole::BodyMedium.style().text_format(fg));
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width() - 42.0);
    let g = p.layout_job(job);
    p.galley(pos2(rect.left() + 14.0, rect.center().y - g.size().y / 2.0), g, fg);
    let icon = egui::Rect::from_center_size(pos2(rect.right() - 20.0, rect.center().y), vec2(20.0, 20.0));
    Icon::ExpandMore.widget(false, if enabled { s.on_surface_variant } else { fg }, 20.0).paint_at(ui, icon);
    enabled && b.clicked()
}

/// Modal dialog with instant search across all IANA time zones (with auto DST) + fixed UTC offsets.
#[derive(Default)]
pub struct TzPicker {
    pub open: bool,
    query: String,
    system_zone: Option<Option<String>>,
}

impl TzPicker {
    pub fn open(&mut self) {
        self.open = true;
        self.query.clear();
        if self.system_zone.is_none() {
            self.system_zone = Some(system::iana_tz());
        }
    }

    pub fn show(&mut self, ctx: &egui::Context, cur_iana: Option<&str>, cur_offset: i32) -> Option<TzChoice> {
        let mut open = self.open;
        let mut picked: Option<TzChoice> = None;
        let mut cancel = false;
        let now = clock::now_ts();
        let sys = self.system_zone.clone().flatten();

        Dialog::new("cm-tz-picker", tr("settings_time_zone"))
            .max_width(480.0)
            .show_with(ctx, &mut open, |ui| {
                let s = Theme::get(ui.ctx()).scheme;
                ui.add_space(8.0);
                let out = SearchBar::new("cm-tz-search")
                    .placeholder(tr("tz_search_placeholder"))
                    .shortcut(false)
                    .show(ui, &mut self.query);
                if out.focused && ui.input(|i| i.key_pressed(Key::Escape)) {
                    self.query.clear();
                }

                // Quick 1-click "Use system time zone" button.
                if let Some(sys_name) = &sys {
                    ui.add_space(10.0);
                    let sys_off = TzSpec::parse(Some(sys_name), cur_offset).offset_min(now);
                    let sys_lbl = tr!("tz_use_system", zone = tz_label(Some(sys_name), sys_off));
                    let is_cur = cur_iana == Some(sys_name.as_str());
                    if ui
                        .add(
                            Button::new(sys_lbl)
                                .icon(if is_cur { Icon::Check } else { Icon::Schedule })
                                .style(if is_cur { Style::Tonal } else { Style::Outlined })
                                .size(Size::S)
                                .id_salt("cm-tz-sys"),
                        )
                        .clicked()
                    {
                        picked = Some((Some(sys_name.clone()), sys_off));
                    }
                }

                ui.add_space(12.0);
                let q = self.query.trim().to_lowercase();
                let q_norm = q.replace('−', "-");

                ScrollArea::vertical().id_salt("cm-tz-list").max_height(320.0).auto_shrink([false, false]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;

                    // 1. IANA zones (automatic DST).
                    ui.label(TypeRole::LabelMedium.emphasized().rich(tr("tz_iana_section"), s.primary));
                    ui.add_space(2.0);
                    if q.is_empty() {
                        for name in POPULAR {
                            if let Some(z) = clock::parse_iana(name) {
                                let off = TzSpec::Iana(z).offset_min(now);
                                if tz_row(ui, z.name(), &utc_label(off), cur_iana == Some(z.name()), ("iana-pop", name)) {
                                    picked = Some((Some(z.name().to_owned()), off));
                                }
                            }
                        }
                    } else {
                        let mut shown_iana = 0usize;
                        for &z in clock::all_iana_zones() {
                            let name = z.name();
                            let off = TzSpec::Iana(z).offset_min(now);
                            let off_s = utc_label(off).to_lowercase().replace('−', "-");
                            let name_l = name.to_lowercase();
                            if name_l.contains(&q) || name_l.replace('_', " ").contains(&q) || off_s.contains(&q_norm) {
                                if tz_row(ui, name, &utc_label(off), cur_iana == Some(name), ("iana", name)) {
                                    picked = Some((Some(name.to_owned()), off));
                                }
                                shown_iana += 1;
                                if shown_iana >= 60 {
                                    break;
                                }
                            }
                        }
                    }

                    // 2. Fixed UTC offsets (no automatic DST).
                    ui.add_space(10.0);
                    ui.label(TypeRole::LabelMedium.emphasized().rich(tr("tz_fixed_section"), s.on_surface_variant));
                    ui.add_space(2.0);
                    for off in offsets(cur_offset) {
                        let lbl = utc_label(off);
                        let lbl_l = lbl.to_lowercase().replace('−', "-");
                        if q.is_empty() || lbl_l.contains(&q_norm) || "utc".contains(&q_norm) {
                            let selected = cur_iana.is_none() && cur_offset == off;
                            if tz_row(ui, &lbl, "", selected, ("utc", off)) {
                                picked = Some((None, off));
                            }
                        }
                    }
                });

                ui.add_space(16.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(Button::new(tr("today_cancel")).style(Style::Text).size(Size::S).id_salt("cm-tz-cancel")).clicked() {
                        cancel = true;
                    }
                });
            });

        if picked.is_some() || cancel {
            open = false;
        }
        self.open = open;
        picked
    }
}

fn tz_row(ui: &mut Ui, primary: &str, secondary: &str, selected: bool, salt: impl std::hash::Hash) -> bool {
    let s = Theme::get(ui.ctx()).scheme;
    let w = ui.available_width();
    let (rect, r) = ui.allocate_exact_size(vec2(w, 42.0), Sense::click());
    let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
    let fill = if selected {
        s.secondary_container
    } else if r.hovered() {
        s.on_surface.gamma_multiply(0.08)
    } else {
        egui::Color32::TRANSPARENT
    };
    let fg = if selected { s.on_secondary_container } else { s.on_surface };
    let sub = if selected { s.on_secondary_container.gamma_multiply(0.8) } else { s.on_surface_variant };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(10), fill);
    let mut job = egui::text::LayoutJob::single_section(primary.to_owned(), TypeRole::BodyMedium.emphasized().text_format(fg));
    job.wrap = egui::text::TextWrapping::truncate_at_width((w * 0.62).max(120.0));
    let g1 = p.layout_job(job);
    p.galley(pos2(rect.left() + 12.0, rect.center().y - g1.size().y / 2.0), g1, fg);
    let g2 = p.layout_no_wrap(secondary.to_owned(), TypeRole::LabelMedium.font_id(), sub);
    p.galley(pos2(rect.right() - 12.0 - g2.size().x, rect.center().y - g2.size().y / 2.0), g2, sub);
    let _ = salt;
    r.clicked()
}

/// The first start: which clock the day goes by. Auto-detects the system's IANA time zone.
#[derive(Default)]
pub struct TimeZoneDialog {
    pick_iana: Option<Option<String>>,
    pick_offset: Option<i32>,
    picker: TzPicker,
    dismissed: bool,
    busy: Arc<AtomicBool>,
}

impl TimeZoneDialog {
    pub fn show(&mut self, ctx: &egui::Context, c: &Ctx<'_>) {
        let shown = c.cfg.ask_time_zone && !self.dismissed && !self.busy.load(Ordering::Relaxed);
        let mut open = shown && !self.picker.open;
        let iana = self.pick_iana.clone().unwrap_or_else(|| c.cfg.tz.clone());
        let off = self.pick_offset.unwrap_or(c.snap.meta.tz_offset_min);

        if let Some((new_iana, new_off)) = self.picker.show(ctx, iana.as_deref(), off) {
            self.pick_iana = Some(new_iana);
            self.pick_offset = Some(new_off);
        }

        let iana = self.pick_iana.clone().unwrap_or_else(|| c.cfg.tz.clone());
        let off = self.pick_offset.unwrap_or(c.snap.meta.tz_offset_min);
        let mut save = false;
        let mut open_picker = false;

        let out = Dialog::new("cm-tz-first", tr("dialog_your_time_zone"))
            .supporting(tr("dialog_the_day_end_the_autolock_and"))
            .max_width(460.0)
            .show_with(ctx, &mut open, |ui| {
                let s = Theme::get(ui.ctx()).scheme;
                ui.add_space(16.0);
                Frame::new()
                    .fill(s.surface_container_high)
                    .corner_radius(CornerRadius::same(16))
                    .inner_margin(Margin::symmetric(16, 12))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(TypeRole::TitleSmall.emphasized().rich(tz_label(iana.as_deref(), off), s.on_surface));
                                let note = if iana.is_some() { tr("tz_auto_dst") } else { tr("tz_fixed_offset_note") };
                                ui.label(TypeRole::BodySmall.style().rich(note, s.on_surface_variant));
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                open_picker = ui.add(Button::new(tr("tz_change_btn")).icon(Icon::Search).style(Style::Tonal).size(Size::S).id_salt("cm-tz-first-pick")).clicked();
                            });
                        });
                    });
                ui.add_space(24.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    save = ui.add(Button::new(tr("overlay_save")).icon(Icon::Check).style(Style::Filled).size(Size::S).id_salt("cm-tz-save")).clicked();
                });
            });

        if !shown {
            return;
        }
        if open_picker {
            self.picker.open();
            return;
        }
        self.pick_iana = Some(iana.clone());
        self.pick_offset = Some(off);
        if out.dismissed && !self.picker.open {
            self.dismissed = true;
            ctx.request_repaint();
        }
        if save {
            ctx.request_repaint();
            let mut cfg = c.cfg.clone();
            cfg.tz = iana;
            cfg.tz_offset_min = off;
            cfg.ask_time_zone = false;
            let busy = self.busy.clone();
            busy.store(true, Ordering::Relaxed);
            c.run(move |s| {
                let r = app::save_config(s, cfg).map(|_| ());
                if r.is_err() {
                    busy.store(false, Ordering::Relaxed);
                }
                r
            });
        }
    }
}
