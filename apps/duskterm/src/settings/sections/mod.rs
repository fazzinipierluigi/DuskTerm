//! The content of each settings page.

mod color_scheme;
mod fields;
mod font_picker;
mod hotkeys;
mod module_pages;
mod pages;
mod profiles;
#[cfg(feature = "stats")]
mod stats_page;

pub(in crate::settings) use module_pages::{AddChain, InstallFields};
pub(in crate::settings) use profiles::PageMenu;
