//! pnpm gestionado por Forja: descarga verificada desde el registro de npm.

mod error;
mod installer;
mod registry;
mod select;
mod store;

pub use error::{Error, Result};
pub use installer::{Installed, PnpmInstaller, default_root, entry_script, installed_in};
pub use registry::{
    DEFAULT_REGISTRY, PnpmRelease, PnpmSpec, Registry, parse_abbreviated, parse_release, pick,
};
pub use select::{PnpmSelection, PnpmSource, choose};
pub use store::{StoreState, classify, query_store_path, store_base};
