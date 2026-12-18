//! Repo abierto en el editor: arbol de archivos, documentos y pestanas.
//!
//! No depende de ninguna interfaz. La UI pide las filas visibles con
//! [`FileTree::rows`] y solo dibuja las que caben en pantalla.

mod document;
mod error;
mod language;
mod tabs;
mod tree;

pub use document::{Document, LineEnding, MAX_FILE_SIZE};
pub use error::{Error, Result};
pub use language::Language;
pub use tabs::{Tab, Tabs};
pub use tree::{EntryKind, FileTree, Row};
