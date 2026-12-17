use std::path::PathBuf;

/// Errores del repo abierto: arbol de archivos y documentos.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// La ruta que se quiere abrir no es una carpeta.
    #[error("no es una carpeta: {0}")]
    NotADirectory(PathBuf),
    /// Fallo de lectura o escritura (permisos, archivo borrado, etc.).
    #[error("no se pudo acceder a {path}: {source}")]
    Io {
        /// Ruta que fallo.
        path: PathBuf,
        /// Error de origen.
        #[source]
        source: std::io::Error,
    },
    /// El archivo parece binario (tiene bytes nulos).
    #[error("{0} parece un archivo binario; no se abre en el editor")]
    Binary(PathBuf),
    /// El archivo no es UTF-8 valido.
    #[error("{0} no esta en UTF-8; otras codificaciones aun no se admiten")]
    NotUtf8(PathBuf),
    /// El archivo supera el tamano maximo del editor.
    #[error("{path} pesa {size} bytes; el maximo es {max}")]
    TooLarge {
        /// Archivo.
        path: PathBuf,
        /// Tamano en bytes.
        size: u64,
        /// Maximo admitido en bytes.
        max: u64,
    },
    /// Alguien cambio el archivo en disco desde que se abrio.
    #[error("{0} cambio en disco desde que se abrio")]
    ChangedOnDisk(PathBuf),
}

impl Error {
    pub(crate) fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}

/// Resultado con el [`Error`] del repo abierto.
pub type Result<T> = std::result::Result<T, Error>;
