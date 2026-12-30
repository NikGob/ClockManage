//! Wolt, the first delivery service of Meals. Wolt has no public API for customers: the JSON
//! parsed here comes from the endpoints wolt.com itself uses, read without an account.

use serde_json::{json, Value};

use crate::meals::{km, short, Product, Venue, MAX_KM};

fn s(v: &Value, k: &str) -> String {
    short(v.get(k).and_then(Value::as_str).unwrap_or_default(), 200)
}

/// Grocery stores of `/v1/pages/venue-list/category-grocery` within `MAX_KM` of `at`, nearest
/// first. A closed one stays (the user orders later); one that is open and still doesn't deliver
/// only sends parcels by post.
pub fn parse_stores(page: &Value, at: (f64, f64)) -> Vec<Venue> {
    let city = s(&page["city_data"], "slug");
    let mut out: Vec<Venue> = Vec::new();
    for item in page["sections"].as_array().into_iter().flatten().flat_map(|sec| sec["items"].as_array().into_iter().flatten()) {
        let v = &item["venue"];
        let slug = s(v, "slug");
        let (Some(lon), Some(lat)) = (v["location"][0].as_f64(), v["location"][1].as_f64()) else { continue };
        let open = v["online"] == json!(true);
        if slug.is_empty() || s(v, "product_line") != "grocery" || (open && v["delivers"] != json!(true)) || out.iter().any(|o| o.slug == slug) {
            continue;
        }
        let d = km(at, (lat, lon));
        if d > MAX_KM {
            continue;
        }
        out.push(Venue {
            url: format!("https://wolt.com/en/{}/{city}/venue/{slug}", s(v, "country").to_lowercase()),
            slug,
            name: s(v, "name"),
            km: (d * 10.0).round() / 10.0,
            eta: s(v, "estimate_range"),
            closed: !open,
            votes: v["rating"]["volume"].as_i64().unwrap_or(0),
            tags: v["tags"].as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect(),
            currency: s(v, "currency"),
            image: s(&item["image"], "url"),
        });
    }
    out.sort_by(|a, b| a.km.total_cmp(&b.km));
    out
}

/// Products of `/v1/pages/search` (target "items"), restaurant dishes among them: the caller
/// keeps those of the stores it knows.
pub fn parse_search(page: &Value) -> Vec<Product> {
    page["sections"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|sec| sec["items"].as_array().into_iter().flatten())
        .filter_map(|item| {
            let m = &item["menu_item"];
            let d = &item["link"]["menu_item_details"];
            let id = s(m, "id");
            let by_weight = d["is_sold_by_weight"] == json!(true);
            let size = d["unit_size"].as_f64().filter(|n| *n >= 1.0).map(|n| n.round() as i64);
            let pack = match (size, d["unit_size_type"].as_str()) {
                (Some(n), Some("weight-in-grams")) if by_weight => format!("~{n} g"),
                (Some(n), Some("weight-in-grams")) => format!("{n} g"),
                (Some(n), Some("volume-in-milliliters")) if n % 1000 == 0 => format!("{} l", n / 1000),
                (Some(n), Some("volume-in-milliliters")) => format!("{n} ml"),
                _ => String::new(),
            };
            // Some goods sold by weight are priced per 100 g.
            let per_kg = if by_weight && d["unit_price_type"] == "per-100g" { 10 } else { 1 };
            (!id.is_empty()).then(|| Product {
                id,
                store: s(d, "venue_slug"),
                title: titled(&s(m, "name"), &pack),
                description: s(d, "description"),
                price: m["price"].as_i64().unwrap_or(0) * per_kg,
                currency: s(m, "currency"),
                by_weight,
                available: m["is_available"] != json!(false),
                image: s(&m["image"], "url"),
            })
        })
        .collect()
}

/// Products of a store's own search, `/venues/slug/{slug}/assortment/items/search`.
pub fn parse_store_search(page: &Value, slug: &str, currency: &str) -> Vec<Product> {
    page["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let id = s(m, "id");
            let weight = &m["sell_by_weight_config"];
            let pack = match weight["grams_per_step"].as_i64() {
                Some(g) => format!("~{g} g"),
                None => s(m, "unit_info"),
            };
            (!id.is_empty()).then(|| Product {
                id,
                store: slug.to_string(),
                title: titled(&s(m, "name"), &pack),
                description: s(m, "description"),
                price: weight["price_per_kg"].as_i64().or(m["price"].as_i64()).unwrap_or(0),
                currency: currency.to_string(),
                by_weight: weight.is_object(),
                available: m["disabled_info"].is_null(),
                image: s(&m["images"][0], "url"),
            })
        })
        .collect()
}

/// The store's own name of a product, with the pack size after it unless the name has it, maybe in
/// other words ("0,25l", "2 ks"). What a piece sold by the kilogram weighs ("~320 g") always shows.
fn titled(name: &str, pack: &str) -> String {
    let squash = |t: &str| t.to_lowercase().split_whitespace().collect::<String>();
    let number = name.trim_end_matches(char::is_alphabetic);
    let unit = name[number.len()..].chars().count();
    let sized = !pack.starts_with('~') && (1..=3).contains(&unit) && number.trim_end().ends_with(|c: char| c.is_ascii_digit());
    if pack.is_empty() || sized || squash(name).contains(&squash(pack)) {
        name.to_string()
    } else {
        format!("{name} {pack}")
    }
}

/// Wolt's image CDNs resize by `?w=`: a phone gets kilobytes, not a full photo.
pub fn sized(url: &str, width: u32) -> String {
    if url.is_empty() {
        String::new()
    } else {
        format!("{url}{}w={width}", if url.contains('?') { '&' } else { '?' })
    }
}

pub fn product_url(venue_url: &str, id: &str) -> String {
    format!("{venue_url}/itemid-{id}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grocery_stores_that_deliver_nearest_first() {
        let venue = |slug: &str, line: &str, at: [f64; 2], online: bool, delivers: bool| {
            json!({ "venue": { "slug": slug, "name": format!("{slug} "), "location": at, "delivers": delivers, "online": online, "country": "CZE", "currency": "CZK",
                               "product_line": line, "estimate_range": "20-30", "rating": { "score": 9.1, "volume": 120 }, "tags": ["grocery"] },
                    "image": { "url": "https://img/s.jpg" } })
        };
        let page = json!({ "city_data": { "slug": "prague" }, "sections": [{ "items": [
            venue("far", "grocery", [14.43, 50.15], true, true),
            venue("closed", "grocery", [14.43, 50.09], false, false),
            venue("near", "grocery", [14.428, 50.082], true, true),
            venue("near", "grocery", [14.428, 50.082], true, true),
            venue("parcels", "grocery", [14.428, 50.082], true, false),
            venue("wine", "alcohol", [14.428, 50.082], true, true),
            venue("bistro", "restaurant", [14.428, 50.082], true, true),
            venue("brno", "grocery", [16.6, 49.2], true, true)
        ]}]});
        let v = parse_stores(&page, (50.0811, 14.4280));
        assert_eq!(v.iter().map(|v| v.slug.as_str()).collect::<Vec<_>>(), ["near", "closed", "far"]);
        assert_eq!(v.iter().map(|v| v.closed).collect::<Vec<_>>(), [false, true, false]);
        assert_eq!(v[0].url, "https://wolt.com/en/cze/prague/venue/near");
        assert_eq!((v[0].name.as_str(), v[0].eta.as_str(), v[0].votes), ("near", "20-30", 120));
    }

    #[test]
    fn distance_is_about_right() {
        let d = km((60.1699, 24.9384), (59.4370, 24.7536));
        assert!((d - 82.0).abs() < 2.0, "{d}");
    }

    #[test]
    fn products_have_their_pack_size_and_price() {
        let hit = |name: &str, price: i64, more: Value| {
            let mut d = json!({ "venue_slug": "delmart", "description": "Fresh,\n  sweet" });
            d.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            json!({ "link": { "menu_item_details": d }, "menu_item": { "id": "a1", "name": name, "price": price, "currency": "CZK", "is_available": true, "image": { "url": "https://img/a1.jpg" } } })
        };
        let p = parse_search(&json!({ "sections": [{ "items": [
            hit("Borůvky vanička 125g", 8990, json!({ "unit_size": 125, "unit_size_type": "weight-in-grams" })),
            hit("Banány", 3400, json!({ "unit_size": 400, "unit_size_type": "weight-in-grams" })),
            hit("Mléko", 3390, json!({ "unit_size": 1000, "unit_size_type": "volume-in-milliliters" })),
            hit("Banány plantainy", 899, json!({ "unit_size": 0, "unit_price_type": "per-100g", "is_sold_by_weight": true }))
        ]}]}));
        assert_eq!(p.iter().map(|p| p.title.as_str()).collect::<Vec<_>>(), ["Borůvky vanička 125g", "Banány 400 g", "Mléko 1 l", "Banány plantainy"]);
        assert_eq!((p[0].store.as_str(), p[0].description.as_str(), p[0].price, p[0].by_weight), ("delmart", "Fresh, sweet", 8990, false));
        assert_eq!((p[3].price, p[3].by_weight), (8990, true));

        let p = parse_store_search(
            &json!({ "items": [
                { "id": "m1", "name": "Albert losos uzený kousky", "price": 7490, "unit_info": "100 g", "disabled_info": null, "sell_by_weight_config": null, "images": [{ "url": "https://img/m1.jpg" }] },
                { "id": "m2", "name": "Losos porce filet", "price": 53500, "unit_info": null, "disabled_info": null, "sell_by_weight_config": { "grams_per_step": 320, "price_per_kg": 53500 } },
                { "id": "m3", "name": "Gone", "price": 900, "disabled_info": { "reason": "sold out" } }
            ]}),
            "albert",
            "CZK",
        );
        assert_eq!((p[0].title.as_str(), p[0].by_weight, p[0].image.as_str()), ("Albert losos uzený kousky 100 g", false, "https://img/m1.jpg"));
        assert_eq!((p[1].title.as_str(), p[1].price, p[1].by_weight), ("Losos porce filet ~320 g", 53500, true));
        assert!(p[1].available && !p[2].available);

        assert_eq!(titled("Olivový olej 0,25l", "250 ml"), "Olivový olej 0,25l");
        assert_eq!(titled("Salát Little Gem 2 ks", "2 pcs"), "Salát Little Gem 2 ks");
        assert_eq!(titled("Dobrá vejce 3 cereálie velikost L", "6 pcs"), "Dobrá vejce 3 cereálie velikost L 6 pcs");
        assert_eq!(titled("Pórek 1 ks", "~186 g"), "Pórek 1 ks ~186 g");

        assert_eq!(sized("https://imageproxy.wolt.com/assets/a", 160), "https://imageproxy.wolt.com/assets/a?w=160");
        assert_eq!(sized("", 160), "");
        assert_eq!(product_url("https://wolt.com/en/cze/prague/venue/albert", "m1"), "https://wolt.com/en/cze/prague/venue/albert/itemid-m1");
    }
}
