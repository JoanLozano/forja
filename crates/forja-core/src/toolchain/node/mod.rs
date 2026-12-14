//! Node: versiones, descarga verificada e instalacion en la carpeta de la app.

mod error;
mod index;
mod platform;
mod version;

pub use error::{Error, Result};
pub use index::{Release, parse_index, resolve};
pub use platform::{Archive, Platform, find_checksum};
pub use version::{Spec, Version};
