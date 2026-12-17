//! Repo abierto en el editor: arbol de archivos con carga perezosa.
//!
//! No depende de ninguna interfaz. La UI pide las filas visibles con
//! [`FileTree::rows`] y solo dibuja las que caben en pantalla.

mod error;
mod tree;

pub use error::{Error, Result};
pub use tree::{EntryKind, FileTree, Row};
