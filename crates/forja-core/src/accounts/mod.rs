//! Cuentas de GitHub (multicuenta).
//!
//! Los metadatos de las cuentas viven en un archivo TOML a nivel de usuario
//! (nunca dentro de un repo). Los tokens nunca se guardan ahi: van solo en el
//! llavero del sistema (ver `store`).

mod device;
mod error;
mod manager;
mod model;
mod registry;
mod store;

pub use device::{CLIENT_ID, DeviceFlow, Identity, SCOPES};
pub use error::{Error, Result};
pub use manager::Accounts;
pub use model::{Account, DEFAULT_HOST, Profile};
pub use registry::Registry;
pub use store::{KeyringStore, MemoryStore, TokenStore};
