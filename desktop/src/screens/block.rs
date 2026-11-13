//! The block screen.

use egui::Ui;

use crate::app::Ctx;

#[derive(Default)]
pub struct Block {}

impl Block {
    pub fn show(&mut self, ui: &mut Ui, c: &mut Ctx<'_>) {
        let _ = (ui, c);
    }

    pub fn entered(&mut self) {}

    pub fn config_changed(&mut self) {}
}
