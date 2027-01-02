//! Places on the map: where the user lives, how far a race is from there, and which town is meant
//! by a name.
//!
//! Pure: the app asks OpenStreetMap for the user's address (`backend/src/address.rs`) and
//! Open-Meteo's search for towns (`backend/src/coach.rs`), which needs no key. Its towns are those
//! of GeoNames (CC BY 4.0).

use std::cmp::Reverse;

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
    /// The most km that `rough` moves a point.
    pub const ROUGH: u32 = 8;

    /// In a straight line, whole km.
    pub fn km(self, to: Point) -> u32 {
        let (a, b) = (self.lat.to_radians(), to.lat.to_radians());
        let half = |angle: f64| (angle / 2.0).sin().powi(2);
        let h = half(b - a) + a.cos() * b.cos() * half((to.lon - self.lon).to_radians());
        (12_742.0 * h.sqrt().min(1.0).asin()).round() as u32
    }

    /// To a tenth of a degree, about ten km: all that the coach's AI learns of where the user lives.
    pub fn rough(self) -> Point {
        let tenth = |degrees: f64| (degrees * 10.0).round() / 10.0;
        Point { lat: tenth(self.lat), lon: tenth(self.lon) }
    }
}

/// Where the user lives (Settings → Address): the stores of Meals deliver there, and the coach of
/// Sport looks for races around it. Saved only as the map has found it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Address {
    /// As the user typed it.
    pub text: String,
    /// What the map found for it, to check it by eye.
    pub place: String,
    pub at: Option<Point>,
}

impl Address {
    /// The country of what the map found ("Vinohrady, Praha, 120 00, Česko"); coordinates typed as
    /// the address have none, and neither has a street with its number at the end.
    pub fn country(&self) -> &str {
        let (_, last) = self.place.rsplit_once(',').unwrap_or_default();
        if last.contains(char::is_alphabetic) && !last.contains(char::is_numeric) { last.trim() } else { "" }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Town {
    /// The same in every language.
    #[serde(skip)]
    pub id: u64,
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

/// The address to ask for one town by its `id`, with its names in `lang`.
pub fn one(id: u64, lang: &str) -> String {
    format!("https://geocoding-api.open-meteo.com/v1/get?id={id}&language={lang}")
}

/// The towns of an answer, with the names they have in its language: "Prague" for "Praha".
pub fn towns(answer: &Value) -> Vec<Town> {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let all = answer["results"].as_array().into_iter().flatten().filter(|r| r["feature_code"].as_str().is_some_and(|code| code.starts_with("PPL")));
    all.filter_map(|r| {
        let at = Point { lat: r["latitude"].as_f64()?, lon: r["longitude"].as_f64()? };
        Some(Town { id: r["id"].as_u64()?, name: text(&r["name"]), region: text(&r["admin1"]), country: text(&r["country"]), code: text(&r["country_code"]), people: r["population"].as_u64().unwrap_or(0), at })
    })
    .collect()
}

/// "Birmingham, Alabama": the name, and what narrows it down.
pub fn name_of(typed: &str) -> &str {
    typed.split(',').next().unwrap_or_default().trim()
}

/// The code of the country that an answer has by that name: "AT" for "Austria".
pub fn country(answer: &Value, name: &str) -> Option<String> {
    let mut all = answer["results"].as_array().into_iter().flatten();
    let found = all.find(|r| r["feature_code"].as_str().is_some_and(|code| code.starts_with("PCL")) && r["name"].as_str().is_some_and(|n| fold(n) == fold(name)))?;
    found["country_code"].as_str().map(Into::into)
}

/// What people call a country where the map has another name.
const COUNTRIES: [(&str, &str); 12] = [
    ("CZ", "czech republic|česko|česká republika|чешская республика"), ("SK", "slovensko"), ("PL", "polska"), ("GB", "uk|great britain|великобритания"), ("NL", "netherlands|holland|голландия"), ("TR", "turkey"),
    ("US", "usa|америка"), ("AE", "uae|оаэ"), ("BY", "белоруссия"), ("MD", "молдавия"), ("KR", "south korea|южная корея"), ("DE", "deutschland"),
];

/// The towns that may be meant, the likeliest first: the largest one that fits. `answers` are those
/// of that name in several languages, in the app's own first: a town shows by its name there.
pub fn meant(typed: &str, answers: &[Vec<Town>]) -> Vec<Town> {
    let (name, all) = (fold(name_of(typed)), || answers.iter().flatten());
    let hints: Vec<String> = typed.split(',').skip(1).map(fold).filter(|h| !h.is_empty()).collect();
    let begins = |text: &str, h: &str| format!(" {}", fold(text)).contains(&format!(" {h}"));
    let called = |code: &str, h: &str| COUNTRIES.iter().any(|(of, names)| *of == code && names.split('|').any(|n| fold(n) == h));
    // "Tábor, Чехия" takes its name from one language and its country from another, maybe from
    // another town there.
    let says = |t: &Town, h: &String| fold(&t.code) == *h || called(&t.code, h) || all().any(|o| o.code == t.code && begins(&o.country, h) || o.id == t.id && begins(&o.region, h));
    // "Frankfurt" is the city on the Main, and not a village in America that is called just that.
    let fit = |t: &Town| { let known = fold(&t.name); if known == name { 10 } else { known.starts_with(&format!("{name} ")) as u64 } };
    let mut found: Vec<(u64, &Town)> = vec![];
    for town in all().filter(|t| !name.is_empty() && fit(t) > 0 && hints.iter().all(|h| says(t, h))) {
        match found.iter_mut().find(|(_, known)| known.id == town.id) {
            Some(known) => known.0 = known.0.max(fit(town)),
            None => found.push((fit(town), all().find(|t| t.id == town.id).expect("it is one of them"))),
        }
    }
    found.sort_by_key(|(fit, town)| Reverse(fit * (town.people + 1)));
    let best = found.first().map(|(fit, _)| *fit);
    found.into_iter().filter(|(fit, _)| Some(*fit) == best).map(|(_, town)| town.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn town(name: &str, region: &str, country: &str, code: &str, people: u64, lat: f64, lon: f64) -> Value {
        json!({ "id": ((lat + 90.0) * 1000.0) as u64 * 1_000_000 + ((lon + 180.0) * 1000.0) as u64, "name": name, "admin1": region, "country": country, "country_code": code, "population": people, "latitude": lat, "longitude": lon, "feature_code": "PPLA" })
    }

    #[test]
    fn towns_are_as_far_apart_as_on_the_map() {
        let (prague, hamburg, nymburk) = (Point { lat: 50.088, lon: 14.4208 }, Point { lat: 53.5507, lon: 9.993 }, Point { lat: 50.1861, lon: 15.0417 });
        assert_eq!((prague.km(hamburg), prague.km(nymburk), prague.km(prague)), (491, 46, 0));
        // Across the 180th meridian.
        assert_eq!(Point { lat: 0.0, lon: 179.5 }.km(Point { lat: 0.0, lon: -179.5 }), 111);
        assert_eq!((prague.rough(), hamburg.rough()), (Point { lat: 50.1, lon: 14.4 }, Point { lat: 53.6, lon: 10.0 }));
        // The corner of a cell on the equator, where they are the largest.
        let corner = Point { lat: 0.0499, lon: 0.0499 };
        assert_eq!(corner.km(corner.rough()), Point::ROUGH);
    }

    #[test]
    fn an_address_tells_its_country() {
        for (place, country) in [("Vinohrady, Praha, 120 00, Česko", "Česko"), ("50.0755, 14.4378", ""), ("Praha, Hlavní 5", ""), ("Praha", ""), ("", "")] {
            assert_eq!(Address { place: place.into(), ..Address::default() }.country(), country, "{place}");
        }
    }

    #[test]
    fn the_answer_gives_the_towns_of_that_name() {
        let mut country = town("Romania", "", "Romania", "RO", 19_000_000, 46.0, 25.0);
        country["feature_code"] = json!("PCLI");
        assert_eq!(super::country(&json!({ "results": [town("Romania", "", "Italy", "IT", 50, 43.0, 12.0), country.clone()] }), " romania").as_deref(), Some("RO"));
        let answer = json!({ "results": [country, town("Prague", "Prague", "Czechia", "CZ", 1_165_581, 50.088, 14.4208), town("Praha", "Central Bohemia", "Czechia", "CZ", 0, 49.6, 13.9), town("Praha Klanovice", "Prague", "Czechia", "CZ", 0, 50.1, 14.7)] });
        assert_eq!(towns(&answer).iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["Prague", "Praha", "Praha Klanovice"]);
        assert_eq!(towns(&json!({ "generationtime_ms": 0.2 })), []);
        assert_eq!(question("Ústí nad", "cs"), "https://geocoding-api.open-meteo.com/v1/search?count=20&format=json&language=cs&name=%C3%9Ast%C3%AD%20nad");
    }

    #[test]
    fn the_largest_town_of_that_name_is_meant() {
        let of = |all: &[Value]| towns(&json!({ "results": all }));
        let meant = |typed: &str, answers: &[Vec<Town>]| super::meant(typed, answers).into_iter().next();
        // In Russian the map knows only a village in America by this name.
        let wien = [of(&[town("Wien", "Висконсин", "США", "US", 800, 44.8, -90.3)]), of(&[town("Wien", "Bundesland Wien", "Österreich", "AT", 1_691_468, 48.2085, 16.3721)])];
        assert_eq!(meant(" wien ", &wien).unwrap().full(), "Wien, Österreich");
        let praha = [of(&[town("Прага", "Прага", "Чехия", "CZ", 1_165_581, 50.088, 14.4208)]), of(&[town("Praha", "Praha", "Tsjekkia", "CZ", 1_165_581, 50.088, 14.4208)])];
        assert_eq!(meant("Praha", &praha).unwrap().full(), "Прага, Чехия");
        for (typed, known) in [("Praha, Чехия", true), ("Praha, Česká republika", true), ("Praha, cz", true), ("Praha, Austria", false)] {
            assert_eq!(meant(typed, &praha).is_some(), known, "{typed}");
        }
        // The app's language has only a hamlet by the name, and the country of both.
        let tabor = [of(&[town("Tábor", "Южноморавский край", "Чехия", "CZ", 0, 49.1, 17.2)]), of(&[town("Tábor", "Jihočeský kraj", "Tsjekkia", "CZ", 34_324, 49.4144, 14.6578)])];
        assert_eq!(meant("Tábor, Чехия", &tabor).unwrap().people, 34_324);
        let frankfurt = [of(&[town("Frankfurt", "Indiana", "United States", "US", 16_422, 40.3, -86.5), town("Frankfurt am Main", "Hessen", "Germany", "DE", 650_000, 50.1155, 8.6842), town("Frankfurt (Oder)", "Brandenburg", "Germany", "DE", 51_691, 52.3471, 14.5506), town("Frankfurters", "", "Germany", "DE", 900_000, 50.0, 8.0)])];
        assert_eq!(super::meant("Frankfurt", &frankfurt).iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["Frankfurt am Main", "Frankfurt (Oder)"]);
        assert_eq!(meant("Frankfurt, USA", &frankfurt).unwrap().people, 16_422);
        let neustadt = [of(&[town("Neustadt", "Rhineland-Palatinate", "Germany", "DE", 53_984, 49.35, 8.14), town("Neustadt", "Bavaria", "Germany", "DE", 12_000, 49.58, 10.61), town("Neustadt", "Ontario", "Canada", "CA", 500, 44.08, -81.0)])];
        for (typed, people) in [("Neustadt", 53_984), ("Neustadt, Bavaria", 12_000), ("Neustadt, ca", 500)] {
            assert_eq!(meant(typed, &neustadt).unwrap().people, people, "{typed}");
        }
        assert_eq!((meant("Neustadt, France", &neustadt), meant("Neustad", &neustadt), meant("", &[])), (None, None, None));
    }
}
