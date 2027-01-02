//! Photos from the internet (the shopping list of Meals): fetched and decoded off the UI thread once, then
//! kept as textures for the rest of the run. A photo that fails to load stays out until `retry`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use egui::{ColorImage, CornerRadius, Rect, Sense, TextureFilter, TextureHandle, TextureOptions, Ui, Vec2};

enum Slot {
    Loading,
    Failed,
    Decoded(ColorImage),
    Ready(TextureHandle),
}

type Cache = Arc<Mutex<HashMap<String, Slot>>>;

fn cache(ui: &Ui) -> Cache {
    let id = egui::Id::new("cm-photos");
    ui.data_mut(|d| d.get_temp_mut_or_default::<Cache>(id).clone())
}

/// Photos that failed (no network yet, say) get another try.
pub fn retry(ui: &Ui) {
    cache(ui).lock().unwrap_or_else(|e| e.into_inner()).retain(|_, slot| !matches!(slot, Slot::Failed));
}

/// Draw `url` filling `size` (cropped to it) with rounded corners. False while it loads or when
/// it failed: the caller shows its own stand-in.
pub fn show(ui: &mut Ui, url: &str, size: Vec2, radius: u8) -> bool {
    if url.is_empty() {
        return false;
    }
    let cache = cache(ui);
    let mut map = cache.lock().unwrap_or_else(|e| e.into_inner());
    let slot = map.entry(url.to_owned()).or_insert_with(|| {
        let (url, cache, ctx) = (url.to_owned(), cache.clone(), ui.ctx().clone());
        std::thread::spawn(move || {
            let slot = fetch(&url).map_or(Slot::Failed, Slot::Decoded);
            cache.lock().unwrap_or_else(|e| e.into_inner()).insert(url, slot);
            ctx.request_repaint();
        });
        Slot::Loading
    });
    if let Slot::Decoded(img) = slot {
        let tex = ui.ctx().load_texture(url, std::mem::take(img), TextureOptions::LINEAR.with_mipmap_mode(Some(TextureFilter::Linear)));
        *slot = Slot::Ready(tex);
    }
    let Slot::Ready(tex) = slot else { return false };
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    // Cover: crop the longer side.
    let [w, h] = tex.size().map(|x| x as f32);
    let (k_img, k_box) = (w / h.max(1.0), size.x / size.y.max(1.0));
    let uv = if k_img > k_box {
        let f = k_box / k_img;
        Rect::from_min_max(egui::pos2((1.0 - f) / 2.0, 0.0), egui::pos2((1.0 + f) / 2.0, 1.0))
    } else {
        let f = k_img / k_box;
        Rect::from_min_max(egui::pos2(0.0, (1.0 - f) / 2.0), egui::pos2(1.0, (1.0 + f) / 2.0))
    };
    egui::Image::new((tex.id(), size)).uv(uv).corner_radius(CornerRadius::same(radius)).paint_at(ui, rect);
    true
}

fn fetch(url: &str) -> Option<ColorImage> {
    let res = crate::updater::http().get(url).timeout(std::time::Duration::from_secs(20)).send().ok()?;
    if !res.status().is_success() {
        return None;
    }
    let bytes = res.bytes().ok()?;
    let mut img = image::load_from_memory(&bytes).ok()?.to_rgba8();
    // A product cut out for a white page stands on white here too.
    for image::Rgba([rgb @ .., a]) in img.pixels_mut() {
        for c in rgb {
            *c = 255 - (u16::from(255 - *c) * u16::from(*a) / 255) as u8;
        }
        *a = 255;
    }
    let (w, h) = (img.width() as usize, img.height() as usize);
    Some(ColorImage::from_rgba_unmultiplied([w, h], img.as_raw()))
}
