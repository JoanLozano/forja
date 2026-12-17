use std::path::PathBuf;

/// Errores al leer el arbol de archivos.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// La ruta que se quiere abrir no es una carpeta.
    #[error("no es una carpeta: {0}")]
    NotADirectory(PathBuf),
    /// Fallo al leer una carpeta (permisos, carpeta borrada, etc.).
    #[error("no se pudo leer {path}: {source}")]
    Io {
        /// Carpeta que fallo.
        path: PathBuf,
        /// Error de origen.
        #[source]
        source: std::io::Error,
    },
}

/// Resultado con el [`Error`] del arbol.
pub type Result<T> = std::result::Result<T, Error>;
