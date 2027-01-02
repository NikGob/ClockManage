//! The address of Settings → Address: OpenStreetMap finds it, and Meals and Sport look from there.

use std::sync::Arc;

use clockmanage_core::geo::{Address, Point};
use clockmanage_core::i18n::tr;

use crate::app::Shared;
use crate::meals::{get_json, http};
use crate::{coach, meals, UiEvent};

/// "60.17, 24.94" as it is, anything else through OpenStreetMap's geocoder.
fn find(text: &str) -> Result<Address, String> {
    let found = |place: &str, lat: f64, lon: f64| Address { text: text.into(), place: place.into(), at: Some(Point { lat, lon }) };
    let nums: Vec<f64> = text.split([',', ' ', ';']).filter(|s| !s.is_empty()).filter_map(|s| s.parse().ok()).collect();
    if nums.len() == 2 && text.chars().all(|c| c.is_ascii_digit() || " .,;-+".contains(c)) && nums[0].abs() <= 90.0 && nums[1].abs() <= 180.0 {
        return Ok(found(text, nums[0], nums[1]));
    }
    let url = reqwest::Url::parse_with_params("https://nominatim.openstreetmap.org/search", &[("q", text), ("format", "jsonv2"), ("limit", "1")]).map_err(|e| e.to_string())?;
    let list = get_json("OpenStreetMap", http().get(url))?;
    let first = list.get(0).ok_or(tr("meals_address_not_found"))?;
    let num = |k: &str| first[k].as_str().and_then(|s| s.parse::<f64>().ok());
    let (lat, lon) = num("lat").zip(num("lon")).ok_or(tr("meals_address_not_found"))?;
    Ok(found(first["display_name"].as_str().unwrap_or(text), lat, lon))
}

/// Finds the typed address on the map and saves it. Waits for the map: never on a UI thread.
pub fn set_address(s: &Arc<Shared>, text: &str) -> Result<Address, String> {
    let address = find(text.trim())?;
    let (first, moved) = {
        let mut g = s.lock();
        let near = |g: &crate::app::Inner| g.cfg.sport.coach.near(g.cfg.tz_spec());
        let (had, was) = (g.cfg.address.at.is_some(), near(&g));
        g.cfg.address = address.clone();
        g.cfg.normalize();
        s.store.save_config(&g.cfg);
        (!had && g.cfg.meals.enabled, near(&g) != was)
    };
    if first {
        meals::start_from_now(s);
    }
    if moved {
        coach::switched(s);
    }
    s.host.event(UiEvent::Config);
    Ok(address)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sport::tests::app;
    use clockmanage_core::tr;

    #[test]
    fn meals_and_sport_look_from_one_address() {
        let (shared, _, dir) = app("address");
        // Settings as a window has them open, with Meals still off.
        let mut old = shared.lock().cfg.clone();
        // Coordinates are their own place on the map.
        let address = set_address(&shared, " 50.0712, 14.4467 ").unwrap();
        assert_eq!((address.text.as_str(), address.at), ("50.0712, 14.4467", Some(Point { lat: 50.0712, lon: 14.4467 })));
        assert!(std::fs::read_to_string(dir.join("config.json")).unwrap().contains("50.0712, 14.4467"));
        (old.meals.enabled, old.sport.coach.enabled) = (true, true);
        let saved = crate::app::apply_config(&shared, old).unwrap();
        assert_eq!(saved.address, address, "a window opened before brings the old one back");
        assert_eq!(coach::coach_state(&shared).around, tr!("coach_up_to_km_from_your_address", km = 50));
        assert_ne!(meals::meals_state(&shared).lines.note, tr("address_add_your_address_first"));
        // Only the coach's races are looked for anew, and only after a real move.
        let asked = || coach::coach_state(&shared).next;
        let before = asked();
        set_address(&shared, "50.0713, 14.4468").unwrap();
        assert_eq!(asked(), before);
        let _ = std::fs::remove_dir_all(dir);
    }
}
