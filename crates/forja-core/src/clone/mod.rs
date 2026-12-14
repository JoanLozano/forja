//! Clonado de repos a `~/work/<dueño>/<repo>` o `~/personal/<repo>`.

mod error;
mod fetch;
mod install;
mod paths;

pub use error::{Error, Result};
pub use fetch::{Stage, clone_repo};
pub use install::{InstallError, InstallPlan, build_command, plan_install, run_install};
pub use paths::{Roots, destination};
