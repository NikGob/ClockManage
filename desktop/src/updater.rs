//! Self-update of the egui app. For now it only reports the state: the Tauri app updates
//! itself, and the egui one runs from a build.

use std::sync::Arc;

use clockmanage_backend::{Shared, UpdateStatus};
use clockmanage_core::i18n::tr;

pub struct EguiUpdater;

impl clockmanage_backend::Updater for EguiUpdater {
    fn status(&self) -> UpdateStatus {
        UpdateStatus { state: "idle", ..Default::default() }
    }

    fn check(&self, _shared: &Arc<Shared>, _manual: bool) {}

    fn install(&self, _shared: &Arc<Shared>, _auto: bool) -> Result<(), String> {
        Err(tr("updater_no_downloaded_update").into())
    }
}
