//! "Адрес": where the user lives, for the stores of Meals and the races of Sport.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use clockmanage_backend::address::set_address;
use clockmanage_core::i18n::tr;
use clockmanage_core::tr;
use egui::{vec2, Align, Key, Layout, Ui};
use nikgob_md3e::components::Style;
use nikgob_md3e::{Icon, Theme};

use super::{btn, item, section, sides, Badge, Settings};
use crate::app::Ctx;
use crate::screens::meals::{field, para, Kind, D_STYLE};

#[derive(Default)]
pub(super) struct AddressState {
    /// The address being typed (`None`: the saved one shows).
    typed: Option<String>,
    saved: Arc<AtomicBool>,
    finding: Arc<AtomicBool>,
}

impl Settings {
    pub(super) fn address(&mut self, ui: &mut Ui, c: &Ctx<'_>) {
        let (state, address) = (&mut self.address, &c.cfg.address);
        if state.saved.swap(false, Ordering::Relaxed) {
            state.typed = None;
        }
        super::jump(ui, "address");
        section(ui, Some(tr("settings_address")), Some(tr("settings_where_you_live")), |ui| {
            item(ui, false, |ui| {
                let finding = state.finding.load(Ordering::Relaxed);
                let mut text = state.typed.clone().unwrap_or_else(|| address.text.clone());
                // The button first, from the right; the field takes the rest.
                ui.allocate_ui_with_layout(vec2(ui.available_width(), 40.0), Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    let clicked = btn(ui, tr("meals_find"), Some(Icon::Search), Style::Tonal, !finding).clicked();
                    let w = ui.available_width().max(1.0);
                    let r = field(ui, "address", &mut text, tr("meals_street_house_city"), w, Kind::Text);
                    if r.changed() {
                        state.typed = Some(text.clone());
                    }
                    let entered = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    if (clicked || entered) && !finding && !text.trim().is_empty() {
                        state.finding.store(true, Ordering::Relaxed);
                        let (finding, saved) = (state.finding.clone(), state.saved.clone());
                        c.run_say(move |s| {
                            let found = set_address(s, &text);
                            finding.store(false, Ordering::Relaxed);
                            saved.store(found.is_ok(), Ordering::Relaxed);
                            found.map(|address| address.place)
                        });
                    }
                });
            });
            let found = if address.at.is_some() { tr!("meals_found", place = address.place) } else { tr("meals_no_address_yet").to_owned() };
            item(ui, false, |ui| {
                let badge = Badge::soft(ui, Icon::Pin);
                let color = Theme::get(ui.ctx()).scheme.on_surface_variant;
                sides(ui, Some(badge), |ui| para(ui, &found, D_STYLE, color), |_| ())
            });
        });
    }
}
