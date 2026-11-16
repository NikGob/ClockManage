//! Material 3 Expressive foundations for egui: colour roles generated from a
//! seed, the type scale on Roboto Flex, Material Symbols icons,
//! shape/state/elevation/size-class/motion tokens, a [`Theme`] stored in the
//! egui context, and the components built on them. Shared with music.nikgob.
//!
//! Start-up, once per context:
//!
//! ```ignore
//! let mut fonts = egui::FontDefinitions::default();
//! nikgob_md3e::typography::install_fonts(&mut fonts);
//! ctx.set_fonts(fonts);
//! nikgob_md3e::icons::install(&ctx);
//! Theme::new(ColorScheme::from_seed(seed, SchemeVariant::Content, true, Contrast::Standard), true)
//!     .install(&ctx);
//! ```

pub mod color;
pub mod components;
pub mod icons;
pub mod system;
pub mod theme;
pub mod tokens;
pub mod typography;

pub use color::{
    ColorScheme, Contrast, SchemeVariant, contrast_ratio, from_hct, lerp_color, max_chroma, over,
    seed_from_image, to_hct, with_opacity,
};
pub use icons::Icon;
pub use nikgob_motion::{Animated, Spring};
/// Shapes and their egui painting (fills of concave outlines among them).
pub use nikgob_shapes as shapes;
pub use theme::Theme;
pub use tokens::{Elevation, Motion, SizeClass, size_class};
pub use typography::{TypeRole, TypeStyle};
