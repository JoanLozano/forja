//! Errores del toolchain de pnpm.

/// Resultado del modulo de pnpm.
pub type Result<T> = std::result::Result<T, Error>;

/// Errores posibles al resolver, descargar o instalar pnpm.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// La especificacion de version no se entiende.
    #[error("version de pnpm no valida: `{0}` (use `latest`, `10`, `10.4` o `10.4.1`)")]
    InvalidSpec(String),
    /// Ninguna version publicada cumple la especificacion.
    #[error("no hay una version de pnpm que cumpla `{0}`")]
    NoMatch(String),
    /// La respuesta del registro no se pudo interpretar.
    #[error("respuesta invalida del registro de npm: {0}")]
    BadMetadata(#[from] serde_json::Error),
    /// El hash publicado no es un `sha512` valido.
    #[error("hash de integridad no valido para pnpm {0}")]
    BadIntegrity(String),
    /// El registro apunta a una URL de descarga fuera de su propio origen.
    #[error("URL de descarga no permitida: `{0}`")]
    UntrustedUrl(String),
    /// Fallo de descarga, de checksum o de disco (comun con Node).
    #[error(transparent)]
    Download(#[from] crate::toolchain::node::Error),
}
