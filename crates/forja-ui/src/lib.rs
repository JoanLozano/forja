//! Interfaz grafica de Forja, con GPUI y el editor de `gpui-kit`
//! (ver `docs/adr/0001-framework-ui.md`).
//!
//! La logica vive en `forja-core`; aqui solo se dibuja y se traducen eventos.

mod agent_view;
mod app;
mod changes_view;
mod editor_pane;
mod languages;
mod ports_view;
mod terminal_view;
mod tree_view;

pub use app::run;
