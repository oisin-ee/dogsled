//! The library of the Dogsled web shell: the copied component kit, the typed
//! routes, the frame that stays mounted across them, and Home. The binary's shell
//! provides [`home::Screen`] at the admitted root; the library reads the core's view
//! only through it.
pub mod component_styles;
pub mod components;
pub mod frame;
pub mod home;
pub mod menus;
pub mod routes;

pub use home::{HomeRegions, Screen};
