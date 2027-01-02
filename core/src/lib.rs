//! ClockManage core: platform independent logic of the study timer.
#![recursion_limit = "256"]

pub mod ai;
pub mod clock;
pub mod coach;
pub mod config;
pub mod day;
pub mod geo;
pub mod i18n;
pub mod iphone;
pub mod mcp;
pub mod meals;
pub mod page;
pub mod phone;
pub mod races;
pub mod relay;
pub mod segments;
pub mod sport;
pub mod stats;
pub mod view;
pub mod webpush;
pub mod wolt;

pub use clock::Ts;
pub use config::Config;
pub use day::DayState;
pub use chrono;
