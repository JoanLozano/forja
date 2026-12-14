//! Errores del clonado.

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
}
