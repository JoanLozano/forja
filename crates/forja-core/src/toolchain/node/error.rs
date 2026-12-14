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
    /// Fallo de red o de HTTP al descargar.
    #[error("fallo de descarga: {0}")]
    Http(String),
    /// La descarga no coincide con el SHA256 publicado: no se instala.
    #[error(
        "el SHA256 de `{file}` no coincide (esperado {expected}, recibido {actual}); se descarto la descarga"
    )]
    ChecksumMismatch {
        /// Archivo descargado.
        file: String,
        /// Valor publicado por nodejs.org.
        expected: String,
        /// Valor calculado.
        actual: String,
    },
    /// La descarga supera el tamaño maximo permitido.
    #[error("la descarga supera el limite de {0} bytes")]
    TooLarge(u64),
    /// Fallo de lectura o escritura en disco.
    #[error("error de E/S en {path}: {source}")]
    Io {
        /// Ruta afectada.
        path: std::path::PathBuf,
        /// Error original.
        source: std::io::Error,
    },
    /// El archivo descargado esta danado o no se puede leer.
    #[error("archivo comprimido invalido: {0}")]
    BadArchive(String),
    /// El archivo contiene una entrada que intentaria escribir fuera del destino.
    #[error("entrada insegura en el archivo comprimido: `{0}`")]
    UnsafeEntry(String),
    /// No se pudo localizar la carpeta de datos del usuario.
    #[error("no se pudo determinar la carpeta de datos del usuario")]
    NoDataDir,
    /// La version pedida no esta instalada.
    #[error("Node {0} no esta instalado")]
    NotInstalled(super::Version),
    /// El archivo extraido no contiene el ejecutable de Node.
    #[error("el archivo descargado no contiene el ejecutable de Node")]
    MissingBinary,
}
