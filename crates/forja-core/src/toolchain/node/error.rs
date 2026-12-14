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
    /// Este sistema operativo o arquitectura no tiene binarios oficiales soportados.
    #[error("plataforma no soportada: {os}-{arch}")]
    UnsupportedPlatform {
        /// Sistema operativo.
        os: String,
        /// Arquitectura.
        arch: String,
    },
    /// `SHASUMS256.txt` no incluye el archivo pedido.
    #[error("no hay checksum publicado para `{0}`")]
    NoChecksum(String),
    /// El checksum publicado no tiene el formato esperado.
    #[error("checksum con formato invalido para `{0}`")]
    BadChecksum(String),
}
