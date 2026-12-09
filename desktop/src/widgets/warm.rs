//! Glyphs rastered ahead. egui rasters a glyph the first time a text needs it at that font and
//! size, so the first look at a screen full of new text (Settings) took one frame of ~100 ms,
//! right in its entrance. Soon after the start, while the app usually still sits in the tray,
//! this lays out the alphabet once in every font the screens use, one font per frame.

use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontId};
use nikgob_md3e::{TypeRole, TypeStyle};

/// Sizes and weights the screens set by hand (`TypeStyle::new`), besides the type scale.
const CUSTOM: [(f32, u16); 22] = [
    (11.0, 500),
    (11.0, 600),
    (12.0, 400),
    (12.0, 500),
    (12.0, 600),
    (13.0, 600),
    (14.0, 400),
    (14.0, 500),
    (14.0, 600),
    (16.0, 400),
    (16.0, 500),
    (16.0, 600),
    (18.0, 400),
    (20.0, 600),
    (22.0, 400),
    (24.0, 400),
    (28.0, 400),
    (32.0, 400),
    (34.0, 400),
    (36.0, 400),
    (45.0, 400),
    (57.0, 400),
];

const LATIN: &str = " !\"#$%&'()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`abcdefghijklmnopqrstuvwxyz{|}~«»—–…·•→←↑↓№°×−₽€";
const CYRILLIC: &str = "АБВГДЕЁЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯабвгдеёжзийклмнопрстуфхцчшщъыьэюя";

/// Where the warming is: the fonts to go, built on the first step.
#[derive(Default)]
pub struct GlyphWarm {
    fonts: Option<Vec<FontId>>,
    lang: &'static str,
}

impl GlyphWarm {
    /// Lays out the alphabet in the next font; false once every font is done.
    pub fn step(&mut self, ctx: &egui::Context) -> bool {
        let lang = clockmanage_core::i18n::get().key();
        // Another language needs its letters: start over.
        if self.lang != lang {
            self.lang = lang;
            self.fonts = None;
        }
        let fonts = self.fonts.get_or_insert_with(all_fonts);
        let Some(font_id) = fonts.pop() else { return false };
        let text = if lang == "ru" { format!("{LATIN}{CYRILLIC}") } else { LATIN.to_owned() };
        let job = LayoutJob::single_section(text, TextFormat { font_id, color: Color32::WHITE, ..TextFormat::default() });
        ctx.fonts_mut(|f| {
            let _ = f.layout_job(job);
        });
        true
    }
}

/// Every font of the type scale (plain and emphasized) and of [`CUSTOM`], once each.
fn all_fonts() -> Vec<FontId> {
    let mut out: Vec<FontId> = vec![];
    let styles = TypeRole::ALL.iter().flat_map(|r| [r.style(), r.emphasized()]).chain(CUSTOM.iter().map(|&(size, weight)| TypeStyle::new(size, size, weight, 0.0)));
    for st in styles {
        let id = st.font_id();
        if !out.contains(&id) {
            out.push(id);
        }
    }
    // Popped from the end: the small body sizes most screens use come first.
    out.sort_by(|a, b| b.size.total_cmp(&a.size));
    out
}
