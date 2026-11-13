//! The plan screen.

use clockmanage_core::day::PlanBlock;
use clockmanage_core::i18n::tr;
use egui::Ui;

use crate::app::Ctx;

/// "3 h 30 min · Math, Physics": the study time (segments are not study) and the names.
pub fn summary(plan: &[PlanBlock]) -> String {
    if plan.is_empty() {
        return tr("ui_no_plan").into();
    }
    let total: u32 = plan.iter().filter(|b| b.kind.is_study()).map(|b| b.minutes).sum();
    let (h, m) = (total / 60, total % 60);
    let mut time = vec![];
    if h > 0 {
        time.push(format!("{h} {}", tr("ui_h")));
    }
    if m > 0 || h == 0 {
        time.push(format!("{m} {}", tr("overlay_min")));
    }
    format!("{} · {}", time.join(" "), plan.iter().map(|b| b.name.as_str()).collect::<Vec<_>>().join(", "))
}

#[derive(Default)]
pub struct Plan {}

impl Plan {
    pub fn show(&mut self, ui: &mut Ui, c: &mut Ctx<'_>) {
        let _ = (ui, c);
    }

    pub fn entered(&mut self) {}

    pub fn config_changed(&mut self) {}
}
