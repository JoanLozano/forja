//! Configuracion personal del toolchain, a nivel de usuario. Nunca dentro de un repo.

use std::fs;
use std::path::{Path, PathBuf};

use directories::ProjectDirs;
use serde::{Deserialize, Serialize};

use super::project::NodeRequest;

/// Errores de la configuracion de usuario.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// No se pudo localizar la carpeta de configuracion del usuario.
    #[error("no se pudo determinar la carpeta de configuracion del usuario")]
    NoConfigDir,
    /// Fallo de lectura o escritura.
    #[error("error de E/S en {path}: {source}")]
    Io {
        /// Archivo afectado.
        path: PathBuf,
        /// Error original.
        source: std::io::Error,
    },
    /// El archivo no es TOML valido.
    #[error("configuracion invalida ({path}): {source}")]
    Parse {
        /// Archivo afectado.
        path: PathBuf,
        /// Error original.
        source: toml::de::Error,
    },
    /// No se pudo serializar.
    #[error("no se pudo guardar la configuracion: {0}")]
    Serialize(#[from] toml::ser::Error),
    /// La version indicada no se entiende.
    #[error(transparent)]
    BadRequest(#[from] super::project::ParseRequestError),
    /// La version de pnpm indicada no se entiende.
    #[error("{0}")]
    BadPnpm(String),
    /// La ruta del store debe ser absoluta.
    #[error("la ruta del store debe ser absoluta: {0}")]
    RelativeStore(PathBuf),
}

/// Resultado de este modulo.
pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Pin {
    path: String,
    node: String,
}

/// Preferencias personales: version por defecto y fijaciones por proyecto.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    default_node: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    default_pnpm: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pnpm_store: Option<String>,
    /// El usuario ya reviso o confirmo el store de pnpm (no se vuelve a preguntar).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pnpm_store_ack: bool,
    #[serde(default, rename = "pin", skip_serializing_if = "Vec::is_empty")]
    pins: Vec<Pin>,
}

fn same_path(a: &str, b: &str) -> bool {
    if cfg!(windows) {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

fn key(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

impl UserConfig {
    /// `toolchain.toml` en la carpeta de configuracion del usuario.
    ///
    /// # Errors
    /// [`Error::NoConfigDir`] si el sistema no indica la carpeta de configuracion.
    pub fn default_path() -> Result<PathBuf> {
        ProjectDirs::from("", "", "forja")
            .map(|d| d.config_dir().join("toolchain.toml"))
            .ok_or(Error::NoConfigDir)
    }

    /// Carga la configuracion; si el archivo no existe, devuelve una vacia.
    ///
    /// # Errors
    /// [`Error::Io`] o [`Error::Parse`].
    pub fn load(path: &Path) -> Result<Self> {
        match fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text).map_err(|source| Error::Parse {
                path: path.to_owned(),
                source,
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(source) => Err(Error::Io {
                path: path.to_owned(),
                source,
            }),
        }
    }

    /// Guarda la configuracion, creando la carpeta si hace falta.
    ///
    /// # Errors
    /// [`Error::Io`] o [`Error::Serialize`].
    pub fn save(&self, path: &Path) -> Result<()> {
        let io = |source| Error::Io {
            path: path.to_owned(),
            source,
        };
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(io)?;
        }
        fs::write(path, toml::to_string_pretty(self)?).map_err(io)
    }

    /// Version de Node por defecto personal, si hay una valida.
    #[must_use]
    pub fn default_node(&self) -> Option<NodeRequest> {
        self.default_node.as_deref()?.parse().ok()
    }

    /// Fija la version por defecto personal.
    ///
    /// # Errors
    /// [`Error::BadRequest`] si no se entiende.
    pub fn set_default_node(&mut self, request: &str) -> Result<()> {
        request.parse::<NodeRequest>()?;
        self.default_node = Some(request.trim().to_owned());
        Ok(())
    }

    /// Version de pnpm por defecto personal (para repos sin `packageManager`).
    #[must_use]
    pub fn default_pnpm(&self) -> Option<super::pnpm::PnpmSpec> {
        self.default_pnpm.as_deref()?.parse().ok()
    }

    /// Fija la version de pnpm por defecto personal.
    ///
    /// # Errors
    /// [`Error::BadPnpm`] si no se entiende.
    pub fn set_default_pnpm(&mut self, spec: &str) -> Result<()> {
        spec.parse::<super::pnpm::PnpmSpec>()
            .map_err(|e| Error::BadPnpm(e.to_string()))?;
        self.default_pnpm = Some(spec.trim().to_owned());
        Ok(())
    }

    /// Store de pnpm que Forja pasa a `pnpm`; `None` si no se configuro.
    #[must_use]
    pub fn pnpm_store(&self) -> Option<PathBuf> {
        self.pnpm_store.as_deref().map(PathBuf::from)
    }

    /// `true` si el usuario ya reviso o confirmo el store de pnpm.
    #[must_use]
    pub fn pnpm_store_acknowledged(&self) -> bool {
        self.pnpm_store_ack || self.pnpm_store.is_some()
    }

    /// Marca el store de pnpm como revisado (el existente se respeta).
    pub fn acknowledge_pnpm_store(&mut self) {
        self.pnpm_store_ack = true;
    }

    /// Fija la ruta del store de pnpm (debe ser absoluta).
    ///
    /// # Errors
    /// [`Error::RelativeStore`] si la ruta no es absoluta.
    pub fn set_pnpm_store(&mut self, path: &Path) -> Result<()> {
        if !path.is_absolute() {
            return Err(Error::RelativeStore(path.to_owned()));
        }
        self.pnpm_store = Some(path.to_string_lossy().into_owned());
        Ok(())
    }

    /// Fijacion personal para un proyecto (por su carpeta raiz), si hay una valida.
    #[must_use]
    pub fn pin_for(&self, project: &Path) -> Option<NodeRequest> {
        let k = key(project);
        self.pins
            .iter()
            .find(|p| same_path(&p.path, &k))?
            .node
            .parse()
            .ok()
    }

    /// Fija la version de un proyecto sin tocar el repo.
    ///
    /// # Errors
    /// [`Error::BadRequest`] si no se entiende.
    pub fn set_pin(&mut self, project: &Path, request: &str) -> Result<()> {
        request.parse::<NodeRequest>()?;
        let k = key(project);
        self.pins.retain(|p| !same_path(&p.path, &k));
        self.pins.push(Pin {
            path: k,
            node: request.trim().to_owned(),
        });
        Ok(())
    }

    /// Quita la fijacion de un proyecto. Devuelve `true` si existia.
    pub fn clear_pin(&mut self, project: &Path) -> bool {
        let k = key(project);
        let before = self.pins.len();
        self.pins.retain(|p| !same_path(&p.path, &k));
        self.pins.len() != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_is_empty_config() {
        let tmp = tempfile::tempdir().unwrap();
        let c = UserConfig::load(&tmp.path().join("no.toml")).unwrap();
        assert_eq!(c, UserConfig::default());
        assert!(c.default_node().is_none());
    }

    #[test]
    fn default_and_pins_round_trip() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("cfg").join("toolchain.toml");
        let mut c = UserConfig::default();
        c.set_default_node("lts/jod").unwrap();
        c.set_pin(Path::new("/work/api"), "20").unwrap();
        c.set_pin(Path::new("/work/web"), ">=18 <23").unwrap();
        c.set_pin(Path::new("/work/api"), "22").unwrap(); // reemplaza
        c.save(&path).unwrap();

        let loaded = UserConfig::load(&path).unwrap();
        assert_eq!(loaded, c);
        assert_eq!(loaded.default_node().unwrap().to_string(), "lts/jod");
        assert_eq!(
            loaded.pin_for(Path::new("/work/api")).unwrap().to_string(),
            "22"
        );
        assert_eq!(
            loaded.pin_for(Path::new("/work/web")).unwrap().to_string(),
            ">=18 <23"
        );
        assert!(loaded.pin_for(Path::new("/otro")).is_none());
    }

    #[test]
    fn invalid_versions_are_rejected_and_not_stored() {
        let mut c = UserConfig::default();
        assert!(c.set_default_node("???").is_err());
        assert!(c.set_pin(Path::new("/x"), "system").is_err());
        assert_eq!(c, UserConfig::default());
    }

    #[test]
    fn pnpm_default_and_store_round_trip_and_validate() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("t.toml");
        let mut c = UserConfig::default();
        assert!(c.pnpm_store().is_none() && c.default_pnpm().is_none());
        c.set_default_pnpm("10").unwrap();
        c.set_pnpm_store(tmp.path()).unwrap();
        c.save(&path).unwrap();
        let l = UserConfig::load(&path).unwrap();
        assert_eq!(l.default_pnpm().unwrap().to_string(), "10");
        assert_eq!(l.pnpm_store().unwrap(), tmp.path());

        assert!(c.set_default_pnpm("???").is_err());
        assert!(matches!(
            c.set_pnpm_store(Path::new("relativa/x")),
            Err(Error::RelativeStore(_))
        ));
    }

    #[test]
    fn clear_pin_reports_whether_it_existed() {
        let mut c = UserConfig::default();
        c.set_pin(Path::new("/x"), "22").unwrap();
        assert!(c.clear_pin(Path::new("/x")));
        assert!(!c.clear_pin(Path::new("/x")));
    }

    #[test]
    fn corrupt_file_is_an_error() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("t.toml");
        fs::write(&p, "esto = = no es toml").unwrap();
        assert!(matches!(UserConfig::load(&p), Err(Error::Parse { .. })));
    }
}
