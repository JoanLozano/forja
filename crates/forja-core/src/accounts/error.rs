//! Errores del modulo de cuentas.

use std::path::PathBuf;

/// Resultado del modulo de cuentas.
pub type Result<T> = std::result::Result<T, Error>;

/// Errores posibles al manejar cuentas.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// No se pudo localizar el directorio de configuracion del usuario.
    #[error("no se pudo determinar el directorio de configuracion del usuario")]
    NoConfigDir,
    /// Fallo de lectura o escritura de un archivo.
    #[error("error de E/S en {path}: {source}")]
    Io {
        /// Archivo afectado.
        path: PathBuf,
        /// Error original.
        source: std::io::Error,
    },
    /// El archivo de cuentas no se pudo interpretar.
    #[error("archivo de cuentas invalido ({path}): {source}")]
    Parse {
        /// Archivo afectado.
        path: PathBuf,
        /// Error original.
        source: toml::de::Error,
    },
    /// El archivo de cuentas no se pudo serializar.
    #[error("no se pudo serializar el archivo de cuentas: {0}")]
    Serialize(#[from] toml::ser::Error),
    /// Ya existe una cuenta con ese usuario.
    #[error("la cuenta `{0}` ya existe")]
    Duplicate(String),
    /// No existe una cuenta con ese usuario.
    #[error("la cuenta `{0}` no existe")]
    NotFound(String),
    /// Fallo del llavero del sistema.
    #[error("error del llavero del sistema: {0}")]
    Keyring(#[from] keyring::Error),
    /// Fallo al hablar con la API de GitHub.
    #[error("error de GitHub: {0}")]
    Github(#[from] Box<octocrab::Error>),
    /// El codigo del dispositivo expiro antes de que se autorizara.
    #[error("el codigo de autorizacion expiro; vuelve a empezar")]
    DeviceCodeExpired,
    /// Perfil desconocido (se esperaba `work` o `personal`).
    #[error("perfil desconocido `{0}` (use `work` o `personal`)")]
    UnknownProfile(String),
}
