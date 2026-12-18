//! Errores del agente.

use std::path::PathBuf;

/// Resultado del modulo del agente.
pub type Result<T> = std::result::Result<T, Error>;

/// Errores al instalar, configurar o hablar con el agente.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// No se pudo localizar la carpeta de datos o de configuracion del usuario.
    #[error("no se pudo determinar la carpeta de datos del usuario")]
    NoDataDir,
    /// Fallo de lectura o escritura.
    #[error("error de E/S en {path}: {source}")]
    Io {
        /// Ruta afectada.
        path: PathBuf,
        /// Error original.
        source: std::io::Error,
    },
    /// `agent.toml` no es TOML valido.
    #[error("configuracion del agente invalida ({path}): {source}")]
    Config {
        /// Archivo afectado.
        path: PathBuf,
        /// Error original.
        source: toml::de::Error,
    },
    /// El comando configurado esta vacio o no se entiende.
    #[error("comando del agente no valido: `{0}`")]
    BadCommand(String),
    /// Fallo del toolchain de Node.
    #[error(transparent)]
    Node(#[from] crate::toolchain::node::Error),
    /// No hay un Node 22 o superior gestionado por Forja.
    #[error(
        "el agente necesita Node {0} o superior; instalalo con `forja agent install` o `forja toolchain node install lts`"
    )]
    NodeTooOld(u64),
    /// El adaptador no esta instalado.
    #[error("el adaptador de Claude Code no esta instalado; ejecuta `forja agent install`")]
    NotInstalled,
    /// `npm install` fallo.
    #[error("npm no pudo instalar el adaptador (codigo {code:?}):\n{output}")]
    Npm {
        /// Codigo de salida, si lo hubo.
        code: Option<i32>,
        /// Ultimas lineas de la salida de npm.
        output: String,
    },
    /// Error del protocolo o de la conexion con el agente.
    #[error("agente: {0}")]
    Protocol(String),
    /// El agente pide iniciar sesion antes de trabajar.
    #[error("el agente pide iniciar sesion: {0}")]
    AuthRequired(String),
}
