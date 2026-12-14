//! Errores del clonado.

use std::path::PathBuf;

/// Resultado del modulo de clonado.
pub type Result<T> = std::result::Result<T, Error>;

/// Errores posibles al clonar.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// El nombre de dueño o de repo no es seguro como nombre de carpeta.
    #[error("nombre no valido para usar como carpeta: `{0}`")]
    InvalidName(String),
    /// No se pudo localizar la carpeta personal del usuario.
    #[error("no se pudo determinar la carpeta personal del usuario")]
    NoHomeDir,
    /// La carpeta de destino ya existe y no esta vacia; no se toca.
    #[error("la carpeta de destino ya existe y no esta vacia: {0}")]
    DestinationNotEmpty(PathBuf),
    /// Solo se envia el token a `https://github.com/`.
    #[error("el token solo se envia a https://github.com/, no a `{0}`")]
    UntrustedHost(String),
    /// Fallo de lectura o escritura en el destino.
    #[error("error de E/S en {path}: {source}")]
    Io {
        /// Carpeta afectada.
        path: PathBuf,
        /// Error original.
        source: std::io::Error,
    },
    /// Fallo de git al clonar.
    #[error("fallo al clonar: {0}")]
    Git(String),
}
