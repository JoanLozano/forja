//! Clonado de repos a `~/work/<dueño>/<repo>` o `~/personal/<repo>`.

mod error;
mod fetch;
mod paths;

pub use error::{Error, Result};
pub use fetch::{Stage, clone_repo};
pub use paths::{Roots, destination};
