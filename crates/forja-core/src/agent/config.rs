//! Configuracion personal del agente (`agent.toml`), a nivel de usuario.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use super::{Error, Result};

/// Preferencias del agente.
///
/// ```toml
/// # Sustituye al adaptador que instala Forja, por ejemplo el ejecutable standalone.
/// command = "C:/herramientas/claude-agent-acp.exe"
/// ```
#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentConfig {
    /// Comando del agente ACP, con sus argumentos separados por espacios
    /// (las comillas agrupan). `None` usa el adaptador gestionado por Forja.
    #[serde(default)]
    pub command: Option<String>,
}

impl AgentConfig {
    /// `agent.toml` en la carpeta de configuracion del usuario.
    ///
    /// # Errors
    /// [`Error::NoDataDir`] si el sistema no indica la carpeta de configuracion.
    pub fn default_path() -> Result<PathBuf> {
        crate::dirs::config_dir()
            .map(|d| d.join("agent.toml"))
            .ok_or(Error::NoDataDir)
    }

    /// Carga la configuracion; si el archivo no existe, devuelve una vacia.
    ///
    /// # Errors
    /// [`Error::Io`] o [`Error::Config`].
    pub fn load(path: &Path) -> Result<Self> {
        match fs::read_to_string(path) {
            Ok(text) => Self::parse(&text, path),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(source) => Err(Error::Io {
                path: path.to_owned(),
                source,
            }),
        }
    }

    fn parse(text: &str, path: &Path) -> Result<Self> {
        let config: Self = toml::from_str(text).map_err(|source| Error::Config {
            path: path.to_owned(),
            source,
        })?;
        Ok(Self {
            command: config.command.filter(|c| !c.trim().is_empty()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<AgentConfig> {
        AgentConfig::parse(text, Path::new("agent.toml"))
    }

    #[test]
    fn vacio_usa_el_adaptador_de_forja() {
        assert_eq!(parse("").unwrap(), AgentConfig::default());
        assert_eq!(parse("command = \"  \"").unwrap().command, None);
    }

    #[test]
    fn comando_propio() {
        let config = parse("command = \"mi-agente --acp\"").unwrap();
        assert_eq!(config.command.as_deref(), Some("mi-agente --acp"));
    }

    #[test]
    fn claves_desconocidas_son_error() {
        assert!(matches!(parse("comand = \"x\""), Err(Error::Config { .. })));
    }

    #[test]
    fn archivo_inexistente_es_config_vacia() {
        let path = Path::new("no-existe/agent.toml");
        assert_eq!(AgentConfig::load(path).unwrap(), AgentConfig::default());
    }
}
