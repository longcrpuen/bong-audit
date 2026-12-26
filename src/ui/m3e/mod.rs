//! Material 3 Expressive (M3E) shell foundation & runtime (Waves UI-1a..UI-1e).

mod art_geometry;
pub mod bento;
mod clock;
pub mod color;
pub mod controls;
pub mod decor_system;
pub mod focus;
pub mod layers;
pub mod motion;
pub mod settings;
pub mod shapes;
pub mod shell;
pub mod studio_decor_controls;
mod studio_swatches;
#[cfg_attr(not(test), allow(dead_code))]
pub mod wallpaper;

pub use shell::M3eShellState;
