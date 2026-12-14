//! Clonado de repos a `~/work/<dueño>/<repo>` o `~/personal/<repo>`.

mod error;
mod paths;

pub use error::{Error, Result};
pub use paths::{Roots, destination};
