//! Agente de codigo por ACP (Agent Client Protocol): instalacion del adaptador de
//! Claude Code, sesion y modelo de la conversacion. Ver `docs/adr/0002-agente-acp.md`.

mod changes;
mod config;
mod error;
mod install;
mod session;
mod transcript;

pub use changes::{Changes, FileChange};
pub use config::AgentConfig;
pub use error::{Error, Result};
pub use install::{
    Adapter, AgentCommand, MIN_NODE_MAJOR, NodeRuntime, PACKAGE, VERSION, default_root,
    ensure_node, find_node, pick_node,
};
pub use session::{
    AgentSession, ChoiceKind, Event, PermissionChoice, PermissionRequest, StopReason,
};
pub use transcript::{
    Entry, FileDiff, PlanItem, PlanStatus, ToolEntry, ToolKind, ToolPatch, ToolStatus, Transcript,
    Update,
};
