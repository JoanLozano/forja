//! Repositorios de GitHub: listado por cuenta y agrupacion por propietario.

mod error;
mod group;
mod lister;
mod model;

pub use error::{Error, Result};
pub use group::{OwnerGroup, OwnerKind, group_by_owner};
pub use lister::{PER_PAGE, RepoLister, collect_pages};
pub use model::RepoSummary;
