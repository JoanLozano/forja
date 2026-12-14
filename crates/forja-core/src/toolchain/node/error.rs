//! Errores del toolchain de Node.

/// Resultado del modulo de Node.
pub type Result<T> = std::result::Result<T, Error>;

/// Errores posibles al resolver, descargar o instalar Node.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// La especificacion de version no se entiende.
    #[error("version de Node no valida: `{0}` (use `lts`, `latest`, `22`, `22.11` o `22.11.0`)")]
    InvalidSpec(String),
    /// Ninguna version publicada cumple la especificacion.
    #[error("no hay una version de Node que cumpla `{0}`")]
    NoMatch(String),
    /// El indice de versiones de nodejs.org no se pudo interpretar.
    #[error("indice de versiones de Node invalido: {0}")]
    BadIndex(#[from] serde_json::Error),
}
