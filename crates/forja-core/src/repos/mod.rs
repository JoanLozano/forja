//! Repositorios de GitHub: listado por cuenta y agrupacion por propietario.

mod group;
mod model;

pub use group::{OwnerGroup, OwnerKind, group_by_owner};
pub use model::RepoSummary;
