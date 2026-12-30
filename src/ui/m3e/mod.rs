//! Material 3 Expressive (M3E) shell foundation & runtime (Waves UI-1a..UI-1e).

mod action_island;
mod art_geometry;
pub mod backdrop_cache;
pub mod bento;
mod clock;
pub mod color;
pub mod controls;
pub mod decor_system;
mod explore_view;
pub mod focus;
mod home_view;
pub mod layers;
pub mod motion;
pub mod queue_list;
pub mod settings;
pub mod shapes;
pub mod shell;
pub mod studio_decor_controls;
mod studio_swatches;
pub mod wallpaper;

pub use shell::M3eShellState;
