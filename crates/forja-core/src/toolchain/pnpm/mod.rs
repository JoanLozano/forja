//! pnpm gestionado por Forja: descarga verificada desde el registro de npm.

mod error;
mod installer;
mod registry;

pub use error::{Error, Result};
pub use installer::{Installed, PnpmInstaller, default_root, entry_script, installed_in};
pub use registry::{
    DEFAULT_REGISTRY, PnpmRelease, PnpmSpec, Registry, parse_abbreviated, parse_release, pick,
};
