//! Carpetas de usuario de Forja (configuracion y datos).
//!
//! Por defecto salen del sistema. Las variables `FORJA_CONFIG_DIR` y `FORJA_DATA_DIR`
//! (rutas absolutas) las sustituyen: sirven para pruebas y diagnostico, para no tocar
//! las carpetas reales del usuario. Una variable vacia o con ruta relativa se ignora.

use std::path::PathBuf;

use directories::ProjectDirs;

/// Variable que reemplaza la carpeta de configuracion.
pub const CONFIG_ENV: &str = "FORJA_CONFIG_DIR";
/// Variable que reemplaza la carpeta de datos.
pub const DATA_ENV: &str = "FORJA_DATA_DIR";

fn from_env(name: &str) -> Option<PathBuf> {
    let path = PathBuf::from(std::env::var_os(name)?);
    path.is_absolute().then_some(path)
}

/// Carpeta de configuracion del usuario; `None` si el sistema no la indica.
#[must_use]
pub fn config_dir() -> Option<PathBuf> {
    from_env(CONFIG_ENV)
        .or_else(|| ProjectDirs::from("", "", "forja").map(|d| d.config_dir().to_owned()))
}

/// Carpeta de datos del usuario; `None` si el sistema no la indica.
#[must_use]
pub fn data_dir() -> Option<PathBuf> {
    from_env(DATA_ENV)
        .or_else(|| ProjectDirs::from("", "", "forja").map(|d| d.data_dir().to_owned()))
}
