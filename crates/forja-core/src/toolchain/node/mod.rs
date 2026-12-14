//! Node: versiones, descarga verificada e instalacion en la carpeta de la app.

mod error;
mod index;
mod version;

pub use error::{Error, Result};
pub use index::{Release, parse_index, resolve};
pub use version::{Spec, Version};
