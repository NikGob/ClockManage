//! "Звук и оповещения": the sounds, the cards on top of the screen, the ring's repeat, and
//! buttons that play each sound and show each card.

use clockmanage_backend::app;
use clockmanage_core::i18n::tr;
use clockmanage_core::Config;
use egui::{vec2, Ui};
use nikgob_md3e::components::Style;
use nikgob_md3e::{Icon, Theme, TypeRole};

use super::{btn, galley, item, row, section, sides, stepper, switch, tip, Settings, Step, GAP};
use crate::app::Ctx;

impl Settings {
    pub(super) fn alerts(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, cfg: &mut Config) {
        section(ui, Some(tr("settings_sound_and_alerts")), None, |ui| {
            let mut sound = None;
            row(ui, tr("settings_sound"), None, Some(tr("settings_end_of_work_a_break_and")), |ui| {
                sound = switch(ui, "sound", cfg.sound, tr("settings_sound"), Some(tr("settings_a_ring_at_the_end_of")), true);
            });
            if let Some(on) = sound {
                cfg.sound = on;
                self.save(c, cfg, None);
            }
            let mut overlay = None;
            row(ui, tr("settings_cards_on_top_of_the_screen"), None, Some(tr("settings_alarm_break_nope")), |ui| {
                overlay = switch(ui, "overlay", cfg.overlay, tr("settings_cards_on_top_of_the_screen"), Some(tr("settings_a_hand_drawn_card_on_top")), true);
            });
            if let Some(on) = overlay {
                cfg.overlay = on;
                self.save(c, cfg, None);
            }
            let mut ask_what_now = None;
            row(ui, tr("settings_ask_what_now"), None, Some(tr("settings_offer_a_timer_10_minutes_after")), |ui| {
                ask_what_now = switch(ui, "ask_what_now", cfg.ask_what_now, tr("settings_ask_what_now"), Some(tr("settings_offer_a_timer_10_minutes_after")), true);
            });
            if let Some(on) = ask_what_now {
                cfg.ask_what_now = on;
                self.save(c, cfg, None);
            }
            let mut every = None;
            row(ui, tr("settings_repeat_the_ring_every"), Some(tr("settings_while_the_timer_waits_for_start")), None, |ui| {
                every = stepper(ui, "reminder", cfg.reminder_sec, &Step { min: 15, max: 600, step: 15, unit: tr("settings_s"), ceil: u32::MAX });
            });
            if let Some(n) = every {
                cfg.reminder_sec = n;
                self.save(c, cfg, None);
            }

            // Try each sound and each card.
            item(ui, false, |ui| {
                let sounds = [
                    ("alarm", tr("settings_ring"), Some(Icon::Alarm), tr("settings_end_of_break_ring")),
                    ("break", tr("view_break"), Some(Icon::Coffee), tr("settings_end_of_work_signal")),
                    ("done", tr("day_block"), Some(Icon::Check), tr("settings_block_closed")),
                ];
                if let Some(i) = buttons_line(ui, tr("settings_test"), &sounds.map(|(_, l, i, t)| (l, i, t)), Style::Tonal) {
                    let kind = sounds[i].0;
                    c.run(move |_| {
                        app::test_sound(kind.to_owned());
                        Ok(())
                    });
                }
                ui.add_space(16.0);
                let cards = [("await", tr("settings_ring")), ("break", tr("view_break")), ("block", tr("day_block")), ("nope", tr("app_nope"))];
                if let Some(i) = buttons_line(ui, tr("settings_show_the_card"), &cards.map(|(_, l)| (l, None, "")), Style::Outlined) {
                    let kind = cards[i].0;
                    c.run(move |s| {
                        app::preview_overlay(s, kind.to_owned());
                        Ok(())
                    });
                }
            });
        });
    }
}

/// A title and its buttons (label, icon, tooltip): on one line with the buttons at its end, or,
/// when they don't fit, the buttons under the title in as many lines as they need. The index
/// of the one clicked.
fn buttons_line(ui: &mut Ui, title: &str, items: &[(&str, Option<Icon>, &str)], style: Style) -> Option<usize> {
    let s = Theme::get(ui.ctx()).scheme;
    let gap = 12.0;
    let width: f32 = items.iter().map(|(l, i, _)| galley(ui, l, TypeRole::LabelLarge.emphasized(), s.on_surface).size().x + 32.0 + if i.is_some() { 28.0 } else { 0.0 }).sum::<f32>() + gap * (items.len().saturating_sub(1)) as f32;
    let title_w = galley(ui, title, TypeRole::BodyLarge.style(), s.on_surface).size().x;
    let mut clicked = None;
    let mut one = |ui: &mut Ui, i: usize| {
        let (label, icon, hint) = items[i];
        let r = btn(ui, label, icon, style, true);
        tip(&r, hint);
        if r.clicked() {
            clicked = Some(i);
        }
    };
    if title_w + GAP + width + 8.0 <= ui.available_width() {
        sides(
            ui,
            None,
            |ui| {
                ui.label(TypeRole::BodyLarge.style().rich(title, s.on_surface));
            },
            |ui| {
                // Right to left: the last one first.
                ui.spacing_mut().item_spacing.x = gap;
                for i in (0..items.len()).rev() {
                    one(ui, i);
                }
            },
        );
    } else {
        ui.label(TypeRole::BodyLarge.style().rich(title, s.on_surface));
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(gap, 8.0);
            for i in 0..items.len() {
                one(ui, i);
            }
        });
    }
    clicked
}
