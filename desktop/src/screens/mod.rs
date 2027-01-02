//! The main window's screens, one per destination of the rail.

use std::sync::Arc;

use clockmanage_backend::Shared;
use clockmanage_core::i18n::tr;
use egui::Ui;
use nikgob_md3e::Icon;

use crate::app::Ctx;

pub mod block;
pub mod dialogs;
pub mod log;
pub mod meals;
pub mod plan;
pub mod segmented;
pub mod settings;
pub mod sport;
pub mod today;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Today,
    Plan,
    Meals,
    Sport,
    Block,
    Log,
    Settings,
}

impl Route {
    pub fn label(self) -> String {
        match self {
            Route::Today => tr("main_today"),
            Route::Plan => tr("main_plan"),
            Route::Meals => tr("main_meals"),
            Route::Sport => tr("main_sport"),
            Route::Block => tr("main_blocking"),
            Route::Log => tr("main_log"),
            Route::Settings => tr("main_settings"),
        }
        .to_string()
    }

    pub fn title(self) -> String {
        match self {
            Route::Plan => tr("main_day_plan").to_string(),
            r => r.label(),
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Route::Today => Icon::Timer,
            Route::Plan => Icon::List,
            Route::Meals => Icon::Restaurant,
            Route::Sport => Icon::Fitness,
            Route::Block => Icon::Lock,
            Route::Log => Icon::History,
            Route::Settings => Icon::Settings,
        }
    }
}

#[derive(Default)]
pub struct Screens {
    pub today: today::Today,
    pub plan: plan::Plan,
    pub meals: meals::Meals,
    pub sport: sport::Sport,
    pub block: block::Block,
    pub log: log::Log,
    pub settings: settings::Settings,
}

impl Screens {
    pub fn show(&mut self, route: Route, ui: &mut Ui, c: &mut Ctx<'_>) {
        match route {
            Route::Today => self.today.show(ui, c),
            Route::Plan => self.plan.show(ui, c),
            Route::Meals => self.meals.show(ui, c),
            Route::Sport => self.sport.show(ui, c),
            Route::Block => self.block.show(ui, c),
            Route::Log => self.log.show(ui, c),
            Route::Settings => self.settings.show(ui, c),
        }
    }

    /// A screen was opened from the rail: it reloads what it fetched.
    pub fn entered(&mut self, route: Route, shared: &Arc<Shared>) {
        match route {
            Route::Plan => self.plan.entered(),
            Route::Meals => self.meals.entered(shared),
            Route::Sport => self.sport.entered(),
            Route::Block => self.block.entered(),
            Route::Log => self.log.entered(),
            Route::Settings => self.settings.entered(),
            Route::Today => {}
        }
    }

    /// The config changed (settings, the agent, a paired phone).
    pub fn config_changed(&mut self) {
        self.plan.config_changed();
        self.settings.config_changed();
        self.block.config_changed();
        self.sport.entered();
    }

    pub fn meals_changed(&mut self) {
        self.meals.changed();
    }

    pub fn sport_changed(&mut self) {
        self.sport.entered();
        self.log.sport_changed();
    }

    pub fn iphone_changed(&mut self) {
        self.settings.iphone_changed();
        self.meals.changed();
    }
}
