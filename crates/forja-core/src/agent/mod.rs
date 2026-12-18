//! Agente de codigo por ACP (Agent Client Protocol): instalacion del adaptador de
//! Claude Code y, mas adelante, la sesion. Ver `docs/adr/0002-agente-acp.md`.

mod config;
mod error;
mod install;

pub use config::AgentConfig;
pub use error::{Error, Result};
pub use install::{
    Adapter, AgentCommand, MIN_NODE_MAJOR, NodeRuntime, PACKAGE, VERSION, default_root,
    ensure_node, find_node, pick_node,
};
