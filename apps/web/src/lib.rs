//! The library of the Dogsled web shell: the copied component kit, the typed
//! routes, the frame that stays mounted across them, Home, and the inbox detail. The binary's shell
//! provides [`home::Screen`] at the admitted root; the library reads the core's view
//! only through it.
pub mod ask;
pub mod component_styles;
pub mod components;
pub mod frame;
pub mod home;
pub mod inbox;
pub mod lead;
pub use lead::LeadRegions;
pub mod markdown;
pub mod menus;
pub mod review;
pub mod routes;
pub mod sled;
pub mod team;
#[cfg(test)]
mod test_tree;
pub mod thread;

pub use home::{HomeRegions, Screen};
pub use inbox::InboxRegions;
pub use review::ReviewRegions;
pub use team::TeamRegions;
pub use thread::ThreadRegions;
