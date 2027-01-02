//! The user's API key for a service of their own choice goes only to the address it was checked at.
use std::sync::Arc;

use clockmanage_backend::{app, meals, Host, Paths, Shared, Snapshot, TrayView, UiEvent, UpdateStatus, Updater};
use clockmanage_core::meals::provider;
use serde_json::Value;

struct NoWindow;

impl Host for NoWindow {
    fn state(&self, _: &Snapshot) {}
    fn event(&self, _: UiEvent) {}
    fn notify(&self, _: &str, _: &str) {}
    fn show_overlay(&self, _: &Value, _: bool) {}
    fn hide_overlay(&self) {}
    fn overlay_visible(&self) -> bool {
        false
    }
    fn main_visible(&self) -> bool {
        false
    }
    fn show_main(&self) {}
    fn tray(&self, _: Option<&TrayView>, _: &TrayView) {}
}

impl Updater for NoWindow {
    fn status(&self) -> UpdateStatus {
        UpdateStatus::default()
    }
    fn check(&self, _: &Arc<Shared>, _: bool) {}
    fn install(&self, _: &Arc<Shared>, _: bool) -> Result<(), String> {
        Ok(())
    }
}

#[test]
fn a_key_goes_only_to_the_address_it_was_checked_at() {
    // Nobody listens there: a program on this PC is asked past any proxy.
    std::env::set_var("ALL_PROXY", "http://127.0.0.1:9");
    let dir = std::env::temp_dir().join(format!("cm-address-{}", std::process::id()));
    let shared = clockmanage_backend::start(Paths { data: dir.clone(), apk: None, demo: true }, Box::new(NoWindow), Box::new(NoWindow));
    let (own, openai) = (dir.join("other.key"), dir.join("openai.key"));
    let save = |change: &dyn Fn(&mut clockmanage_core::meals::Meals)| {
        let mut cfg = app::get_config(&shared);
        change(&mut cfg.meals);
        app::save_config(&shared, cfg).unwrap();
    };
    save(&|m| (m.provider, m.api_url) = ("other".into(), "https://one.example/v1".into()));
    std::fs::write(&own, "sealed").unwrap();
    std::fs::write(&openai, "sealed").unwrap();

    save(&|m| m.provider = "openai".into());
    save(&|m| m.provider = "other".into());
    assert!(own.is_file(), "the address is the same");

    save(&|m| m.api_url = "https://two.example/v1".into());
    assert!(!own.exists(), "the key of one.example would go to two.example");
    assert!(openai.is_file(), "the other services keep theirs");

    let mut cfg = app::get_config(&shared);
    cfg.meals.api_url = "https://me:made-up@two.example/v1".into();
    assert!(app::save_config(&shared, cfg).is_err(), "a password in config.json");

    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let here = format!("http://{}/v1", server.server_addr());
    save(&|m| {
        (m.enabled, m.api_url) = (true, here.clone());
        m.models.insert("other".into(), "some-model".into());
    });
    // Asks for the key to be saved, and does `meanwhile` before the service answers.
    let check = |meanwhile: &dyn Fn()| {
        std::thread::scope(|s| {
            let saved = s.spawn(|| meals::meals_set_key(&shared, provider("other"), "made-up-key"));
            let request = server.recv_timeout(std::time::Duration::from_secs(20)).unwrap().expect("nobody asked");
            meanwhile();
            request.respond(tiny_http::Response::from_string(r#"{ "choices": [{ "message": { "content": "OK" } }] }"#)).unwrap();
            saved.join().unwrap()
        })
    };
    // Another service has been picked since: the key still goes to its own.
    save(&|m| m.provider = "openai".into());
    let said = check(&|| ()).unwrap();
    assert!(own.is_file() && said.contains("127.0.0.1"), "{said}");
    // Another address is typed.
    assert!(check(&|| save(&|m| m.api_url = "https://one.example/v1".into())).is_err());
    assert!(!own.exists());
    let _ = std::fs::remove_dir_all(&dir);
}
