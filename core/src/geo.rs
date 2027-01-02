//! Places on the map, for the races near the user: how far one is from another, and which town is
//! meant by a name.
//!
//! Pure: the app asks Open-Meteo's search for towns (`backend/src/coach.rs`), which needs no key.
//! Its towns are those of GeoNames (CC BY 4.0).

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::page::fold;

/// Degrees north and east.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub lat: f64,
    pub lon: f64,
}

impl Point {
    /// In a straight line, whole km.
    pub fn km(self, to: Point) -> u32 {
        let (a, b) = (self.lat.to_radians(), to.lat.to_radians());
        let half = |angle: f64| (angle / 2.0).sin().powi(2);
        let h = half(b - a) + a.cos() * b.cos() * half((to.lon - self.lon).to_radians());
        (12_742.0 * h.sqrt().min(1.0).asin()).round() as u32
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Town {
    pub name: String,
    pub region: String,
    pub country: String,
    /// "CZ".
    pub code: String,
    pub people: u64,
    #[serde(flatten)]
    pub at: Point,
}

impl Town {
    /// "Kladno, Central Bohemia, Czechia".
    pub fn full(&self) -> String {
        // "Praha, Hlavní město Praha" says it twice.
        let region = Some(&self.region).filter(|r| !r.is_empty() && !fold(r).contains(&fold(&self.name)));
        [Some(&self.name), region, Some(&self.country)].into_iter().flatten().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(", ")
    }
}

/// The languages to ask in besides the app's own: together they know most towns by the name that
/// people there or elsewhere write. Norwegian keeps the local names: Wien, Praha, Lisboa.
pub const LANGS: [&str; 7] = ["en", "no", "de", "fr", "ru", "uk", "el"];

/// The address to ask for the towns of that name; `lang`: the language of the name and the answer.
pub fn question(name: &str, lang: &str) -> String {
    let name: String = name.bytes().map(|b| if b.is_ascii_alphanumeric() { char::from(b).to_string() } else { format!("%{b:02X}") }).collect();
    format!("https://geocoding-api.open-meteo.com/v1/search?count=20&format=json&language={lang}&name={name}")
}

/// The towns of an answer that have that name. The best one may have another in this language:
/// "Prague" for "Praha".
pub fn towns(answer: &Value, name: &str) -> Vec<Town> {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let all = answer["results"].as_array().into_iter().flatten().filter(|r| r["feature_code"].as_str().is_some_and(|code| code.starts_with("PPL")));
    let all = all.filter_map(|r| {
        let at = Point { lat: r["latitude"].as_f64()?, lon: r["longitude"].as_f64()? };
        Some(Town { name: text(&r["name"]), region: text(&r["admin1"]), country: text(&r["country"]), code: text(&r["country_code"]), people: r["population"].as_u64().unwrap_or(0), at })
    });
    all.enumerate().filter(|(i, town)| *i == 0 || fold(&town.name) == fold(name)).map(|(_, town)| town).collect()
}

/// "Neustadt, Bavaria": the name, and what narrows it down.
pub fn name_of(typed: &str) -> &str {
    typed.split(',').next().unwrap_or_default().trim()
}

/// The town that is meant, of several the largest one. `answers` are the towns of that name in
/// several languages, in the app's own first: the town shows by its name there.
pub fn meant(typed: &str, answers: &[Vec<Town>]) -> Option<Town> {
    let name = fold(name_of(typed));
    let hints: Vec<String> = typed.split(',').skip(1).map(fold).filter(|h| !h.is_empty()).collect();
    // "Praha, Czechia" takes its name from one language and its country from another.
    let says = |t: &Town, h: &String| fold(&t.code) == *h || fold(&t.region).contains(h) || fold(&t.country).contains(h);
    let fits = |t: &&Town| fold(&t.name) == name && hints.iter().all(|h| answers.iter().flatten().any(|other| other.at == t.at && says(other, h)));
    let town = answers.iter().flatten().filter(fits).max_by_key(|t| t.people)?;
    answers.first()?.iter().find(|t| t.at == town.at).or(Some(town)).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn town(name: &str, region: &str, country: &str, code: &str, people: u64, lat: f64, lon: f64) -> Value {
        json!({ "name": name, "admin1": region, "country": country, "country_code": code, "population": people, "latitude": lat, "longitude": lon, "feature_code": "PPLA" })
    }

    #[test]
    fn towns_are_as_far_apart_as_on_the_map() {
        let (prague, hamburg, nymburk) = (Point { lat: 50.088, lon: 14.4208 }, Point { lat: 53.5507, lon: 9.993 }, Point { lat: 50.1861, lon: 15.0417 });
        assert_eq!((prague.km(hamburg), prague.km(nymburk), prague.km(prague)), (491, 46, 0));
        // Across the 180th meridian.
        assert_eq!(Point { lat: 0.0, lon: 179.5 }.km(Point { lat: 0.0, lon: -179.5 }), 111);
    }

    #[test]
    fn the_answer_gives_the_towns_of_that_name() {
        let mut country = town("Romania", "", "Romania", "RO", 19_000_000, 46.0, 25.0);
        country["feature_code"] = json!("PCLI");
        let answer = json!({ "results": [country, town("Prague", "Prague", "Czechia", "CZ", 1_165_581, 50.088, 14.4208), town("Praha", "Central Bohemia", "Czechia", "CZ", 0, 49.6, 13.9), town("Praha Klanovice", "Prague", "Czechia", "CZ", 0, 50.1, 14.7)] });
        assert_eq!(towns(&answer, "Praha").iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["Prague", "Praha"]);
        assert_eq!(towns(&json!({ "generationtime_ms": 0.2 }), "Xyz"), []);
        assert_eq!(question("Ústí nad", "cs"), "https://geocoding-api.open-meteo.com/v1/search?count=20&format=json&language=cs&name=%C3%9Ast%C3%AD%20nad");
    }

    #[test]
    fn the_largest_town_of_that_name_is_meant() {
        let of = |name: &str, all: &[Value]| towns(&json!({ "results": all }), name);
        // In Russian the map knows only a village in America by this name.
        let wien = [of("Wien", &[town("Wien", "Висконсин", "США", "US", 800, 44.8, -90.3)]), of("Wien", &[town("Wien", "Bundesland Wien", "Österreich", "AT", 1_691_468, 48.2085, 16.3721)])];
        assert_eq!(meant(" wien ", &wien).unwrap().full(), "Wien, Österreich");
        let praha = [of("Praha", &[town("Прага", "Прага", "Чехия", "CZ", 1_165_581, 50.088, 14.4208)]), of("Praha", &[town("Praha", "Praha", "Tsjekkia", "CZ", 1_165_581, 50.088, 14.4208)])];
        assert_eq!(meant("Praha", &praha).unwrap().full(), "Прага, Чехия");
        assert!(meant("Praha, Чехия", &praha).is_some() && meant("Praha, Austria", &praha).is_none());
        let neustadt = [of("Neustadt", &[town("Neustadt", "Rhineland-Palatinate", "Germany", "DE", 53_984, 49.35, 8.14), town("Neustadt", "Bavaria", "Germany", "DE", 12_000, 49.58, 10.61), town("Neustadt", "Ontario", "Canada", "CA", 500, 44.08, -81.0)])];
        for (typed, people) in [("Neustadt", 53_984), ("Neustadt, Bavaria", 12_000), ("Neustadt, ca", 500)] {
            assert_eq!(meant(typed, &neustadt).unwrap().people, people, "{typed}");
        }
        assert_eq!((meant("Neustadt, France", &neustadt), meant("Neustad", &neustadt), meant("", &[])), (None, None, None));
    }
}
