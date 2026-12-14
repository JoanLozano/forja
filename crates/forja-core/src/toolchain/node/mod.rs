//! Node: versiones, descarga verificada e instalacion en la carpeta de la app.

pub(crate) mod download;
mod error;
mod extract;
mod index;
mod installer;
mod platform;
mod version;

pub use download::{Digests, Dist, HttpTransport, Transport, download_verified, fetch_index};
pub use error::{Error, Result};
pub use extract::extract;
pub use index::{Release, parse_index, resolve};
pub use installer::{Installed, NodeInstaller, default_root, installed_in};
pub use platform::{Archive, Platform, find_checksum};
pub use version::{Spec, Version};
