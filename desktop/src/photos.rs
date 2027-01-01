//! Photos from the internet (the shopping list of Meals, the races of Sport): fetched and decoded off the
//! UI thread once, then kept as textures for the rest of the run. A photo that fails to load stays out
//! until `retry`.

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
    !url.is_empty() && draw(ui, url, size, radius, fetch) == Some(true)
}

/// Like [`show`], the first of `urls` that turns out to be a photo. They may be of any site.
pub fn of_a_site(ui: &mut Ui, urls: &[String], size: Vec2, radius: u8) -> bool {
    urls.iter().find_map(|url| draw(ui, url, size, radius, fetch_of_a_site)).unwrap_or(false)
}

/// Whether it is drawn now or still loads; `None`: it failed.
fn draw(ui: &mut Ui, url: &str, size: Vec2, radius: u8, fetch: fn(&str) -> Option<ColorImage>) -> Option<bool> {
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
    let tex = match slot {
        Slot::Ready(tex) => tex,
        Slot::Failed => return None,
        _ => return Some(false),
    };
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
    Some(true)
}

fn fetch_of_a_site(url: &str) -> Option<ColorImage> {
    /// Decoded one at a time: a camera's photo takes a hundred megabytes.
    static ONE: Mutex<()> = Mutex::new(());
    let bytes = clockmanage_backend::web::picture(url).ok()?;
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    photo(&bytes)
}

/// A picture of any size and shape, from a site nobody vouches for, made small enough to keep. A
/// logo or an advertising strip is no photo.
fn photo(bytes: &[u8]) -> Option<ColorImage> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(160 << 20);
    reader.limits(limits);
    let img = reader.decode().ok()?;
    let (w, h) = (img.width(), img.height());
    if w < 300 || h < 180 || !(0.6..2.6).contains(&(w as f32 / h as f32)) {
        return None;
    }
    let img = if w.max(h) > 1000 { img.thumbnail(1000, 1000) } else { img }.to_rgba8();
    if img.pixels().filter(|p| p.0[3] < 250).count() * 20 > (img.width() * img.height()) as usize {
        return None;
    }
    Some(ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw()))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_logo_or_a_strip_is_no_photo() {
        let size = |w, h, alpha| {
            let mut png = std::io::Cursor::new(vec![]);
            image::RgbaImage::from_pixel(w, h, image::Rgba([200, 90, 40, alpha])).write_to(&mut png, image::ImageFormat::Png).unwrap();
            photo(&png.into_inner()).map(|img| img.size)
        };
        assert_eq!(size(1200, 630, 255), Some([1000, 525]));
        assert_eq!(size(400, 300, 255), Some([400, 300]), "a small one stays as it is");
        assert_eq!([size(590, 200, 255), size(200, 200, 255), size(300, 900, 255), size(800, 500, 0)], [None; 4]);
        assert!(photo(b"<html>no picture</html>").is_none());
    }
}
