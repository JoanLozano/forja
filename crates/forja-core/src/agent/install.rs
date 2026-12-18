//! Instalacion del adaptador ACP de Claude Code en la carpeta de datos de la app.
//!
//! Estructura: `<raiz>/<version>/node_modules/...`. Se instala con el `npm` del Node
//! que gestiona Forja, en una carpeta temporal que solo se renombra al final. Nunca
//! se instala dentro de un repo ni se toca el `PATH` del usuario: el `PATH` con el
//! Node de Forja solo se le pasa al proceso hijo.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::toolchain::node::{NodeInstaller, Platform, Release, Spec, Transport, Version};

use super::{AgentConfig, Error, Result};

/// Paquete npm del adaptador (ver `docs/adr/0002-agente-acp.md`).
pub const PACKAGE: &str = "@agentclientprotocol/claude-agent-acp";
/// Version fijada del adaptador; se sube a mano.
pub const VERSION: &str = "0.118.1";
/// Node minimo que pide el adaptador.
pub const MIN_NODE_MAJOR: u64 = 22;

/// Lineas de la salida de npm que se guardan en el error.
const NPM_TAIL: usize = 25;

/// Carpeta por defecto: `<datos del usuario>/forja/agents/claude-agent-acp`.
///
/// # Errors
/// [`Error::NoDataDir`] si el sistema no indica la carpeta de datos.
pub fn default_root() -> Result<PathBuf> {
    crate::dirs::data_dir()
        .map(|d| d.join("agents").join("claude-agent-acp"))
        .ok_or(Error::NoDataDir)
}

/// Un Node instalado por Forja.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeRuntime {
    /// Version.
    pub version: Version,
    /// Carpeta de instalacion.
    pub dir: PathBuf,
    /// Plataforma (para las rutas internas).
    pub platform: Platform,
}

impl NodeRuntime {
    /// Ruta del ejecutable `node`.
    #[must_use]
    pub fn node_binary(&self) -> PathBuf {
        self.dir.join(self.platform.node_binary())
    }

    /// Ruta del script de `npm`.
    #[must_use]
    pub fn npm_cli(&self) -> PathBuf {
        self.dir.join(self.platform.npm_cli())
    }

    /// Carpeta con el ejecutable `node`, para anteponerla al `PATH` del hijo.
    #[must_use]
    pub fn bin_dir(&self) -> PathBuf {
        self.node_binary()
            .parent()
            .map_or_else(|| self.dir.clone(), Path::to_owned)
    }

    /// `PATH` del proceso actual con la carpeta de este Node delante.
    #[must_use]
    pub fn child_path(&self) -> OsString {
        let current = std::env::var_os("PATH").unwrap_or_default();
        let dirs = std::iter::once(self.bin_dir()).chain(std::env::split_paths(&current));
        std::env::join_paths(dirs).unwrap_or(current)
    }
}

/// La version mas reciente que cumple el minimo del adaptador, prefiriendo LTS.
#[must_use]
pub fn pick_node(installed: &[Release]) -> Option<Version> {
    let usable = || {
        installed
            .iter()
            .filter(|r| r.version.major >= MIN_NODE_MAJOR)
    };
    usable()
        .filter(|r| r.is_lts())
        .map(|r| r.version)
        .max()
        .or_else(|| usable().map(|r| r.version).max())
}

/// Busca un Node valido ya instalado por Forja. No usa la red.
///
/// # Errors
/// Errores de lectura de la carpeta de Node.
pub fn find_node(root: &Path, platform: Platform) -> Result<Option<NodeRuntime>> {
    let installed = crate::toolchain::node::installed_in(root, platform)?;
    Ok(pick_node(&installed).map(|version| NodeRuntime {
        version,
        dir: root.join(version.to_string()),
        platform,
    }))
}

/// Devuelve un Node valido; si no hay ninguno, instala el ultimo LTS.
///
/// # Errors
/// Errores de red o de disco del instalador, o [`Error::NodeTooOld`] si el LTS
/// publicado no llega al minimo.
pub fn ensure_node<T: Transport>(
    installer: &NodeInstaller<T>,
    root: &Path,
    platform: Platform,
) -> Result<NodeRuntime> {
    if let Some(node) = find_node(root, platform)? {
        return Ok(node);
    }
    let lts = installer.install(Spec::Lts)?;
    if lts.version.major < MIN_NODE_MAJOR {
        return Err(Error::NodeTooOld(MIN_NODE_MAJOR));
    }
    Ok(NodeRuntime {
        version: lts.version,
        dir: lts.dir,
        platform,
    })
}

/// El adaptador instalado (o por instalar) en una raiz.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Adapter {
    root: PathBuf,
}

/// Borra una carpeta temporal al salir, haya salido bien o mal.
struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Adapter {
    /// Adaptador en `root`.
    #[must_use]
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    /// Adaptador en la carpeta por defecto.
    ///
    /// # Errors
    /// [`Error::NoDataDir`].
    pub fn at_default_root() -> Result<Self> {
        default_root().map(Self::new)
    }

    /// Carpeta de la version fijada.
    #[must_use]
    pub fn dir(&self) -> PathBuf {
        self.root.join(VERSION)
    }

    /// Script de entrada del adaptador dentro de `dir`.
    #[must_use]
    pub fn entry_script(&self) -> PathBuf {
        entry_script_in(&self.dir())
    }

    /// `true` si la version fijada esta instalada y completa.
    #[must_use]
    pub fn is_installed(&self) -> bool {
        self.entry_script().is_file()
    }

    /// Instala la version fijada con el `npm` de `node`. Devuelve `true` si ya
    /// estaba instalada y no se hizo nada.
    ///
    /// # Errors
    /// [`Error::Npm`] si npm falla, [`Error::Io`] por errores de disco.
    pub fn install(&self, node: &NodeRuntime) -> Result<bool> {
        if self.is_installed() {
            return Ok(true);
        }
        let io = |path: &Path| {
            let path = path.to_owned();
            move |source| Error::Io { path, source }
        };
        fs::create_dir_all(&self.root).map_err(io(&self.root))?;
        let tmp = TempDir(
            self.root
                .join(format!(".tmp-{VERSION}-{}", std::process::id())),
        );
        let _ = fs::remove_dir_all(&tmp.0);
        fs::create_dir_all(&tmp.0).map_err(io(&tmp.0))?;
        let manifest = tmp.0.join("package.json");
        fs::write(
            &manifest,
            "{ \"name\": \"forja-agent\", \"private\": true }\n",
        )
        .map_err(io(&manifest))?;

        let output = Command::new(node.node_binary())
            .arg(node.npm_cli())
            .args(npm_install_args(&tmp.0))
            .current_dir(&tmp.0)
            .env("PATH", node.child_path())
            .env("npm_config_update_notifier", "false")
            .output()
            .map_err(io(&node.node_binary()))?;
        if !output.status.success() {
            return Err(Error::Npm {
                code: output.status.code(),
                output: tail(&output.stdout, &output.stderr),
            });
        }
        if !entry_script_in(&tmp.0).is_file() {
            return Err(Error::Npm {
                code: output.status.code(),
                output: format!("no aparecio {}", entry_script_in(&tmp.0).display()),
            });
        }

        let target = self.dir();
        // Una carpeta a medias de un intento anterior no cuenta como instalada.
        let _ = fs::remove_dir_all(&target);
        fs::rename(&tmp.0, &target).map_err(io(&target))?;
        Ok(false)
    }
}

fn entry_script_in(dir: &Path) -> PathBuf {
    let mut path = dir.join("node_modules");
    path.extend(PACKAGE.split('/'));
    path.join("dist").join("index.js")
}

/// Argumentos de `npm` para instalar la version fijada en `prefix`.
fn npm_install_args(prefix: &Path) -> Vec<OsString> {
    let mut args: Vec<OsString> = ["install", "--prefix"].map(OsString::from).into();
    args.push(prefix.as_os_str().to_owned());
    args.extend(
        [
            "--no-audit",
            "--no-fund",
            "--omit=dev",
            "--loglevel=error",
            &format!("{PACKAGE}@{VERSION}"),
        ]
        .map(OsString::from),
    );
    args
}

fn tail(stdout: &[u8], stderr: &[u8]) -> String {
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(stdout),
        String::from_utf8_lossy(stderr)
    );
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(NPM_TAIL)..].join("\n")
}

/// Como lanzar el agente: programa, argumentos y variables extra.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentCommand {
    /// Programa.
    pub program: PathBuf,
    /// Argumentos.
    pub args: Vec<String>,
    /// Variables de entorno extra para el proceso hijo.
    pub env: Vec<(String, OsString)>,
}

impl AgentCommand {
    /// Comando a partir de la configuracion: el propio del usuario si lo hay, si no
    /// `node <adaptador>` con el Node de Forja.
    ///
    /// # Errors
    /// [`Error::BadCommand`] si el comando propio no se entiende,
    /// [`Error::NotInstalled`] si falta el adaptador y [`Error::NodeTooOld`] si
    /// falta Node.
    pub fn resolve(
        config: &AgentConfig,
        adapter: &Adapter,
        node: Option<&NodeRuntime>,
    ) -> Result<Self> {
        if let Some(command) = &config.command {
            return Self::parse(command);
        }
        if !adapter.is_installed() {
            return Err(Error::NotInstalled);
        }
        let node = node.ok_or(Error::NodeTooOld(MIN_NODE_MAJOR))?;
        Ok(Self {
            program: node.node_binary(),
            args: vec![adapter.entry_script().to_string_lossy().into_owned()],
            env: vec![("PATH".to_owned(), node.child_path())],
        })
    }

    /// Comando que inicia sesion en Claude con el adaptador de Forja: el login
    /// del CLI de Claude que trae el adaptador (abre el navegador). Con `console`,
    /// la cuenta de la consola de Anthropic en vez de la suscripcion.
    ///
    /// # Errors
    /// [`Error::BadCommand`] con un comando propio (Forja no sabe como inicia
    /// sesion), y los mismos que [`AgentCommand::resolve`].
    pub fn login(
        config: &AgentConfig,
        adapter: &Adapter,
        node: Option<&NodeRuntime>,
        console: bool,
    ) -> Result<Self> {
        if let Some(command) = &config.command {
            return Err(Error::BadCommand(format!(
                "{command} (con un comando propio, inicia sesion con su herramienta)"
            )));
        }
        let mut command = Self::resolve(&AgentConfig::default(), adapter, node)?;
        let account = if console { "--console" } else { "--claudeai" };
        command
            .args
            .extend(["--cli", "auth", "login", account].map(str::to_owned));
        Ok(command)
    }

    /// Linea para escribir en el shell de la terminal (PowerShell en Windows, `sh`
    /// en el resto), sin las variables de entorno.
    #[must_use]
    pub fn shell_line(&self) -> String {
        let words = std::iter::once(self.program.to_string_lossy().into_owned())
            .chain(self.args.iter().cloned())
            .map(|w| quote(&w))
            .collect::<Vec<_>>()
            .join(" ");
        if cfg!(windows) {
            format!("& {words}")
        } else {
            words
        }
    }

    /// Separa un comando escrito por el usuario (las comillas agrupan).
    ///
    /// # Errors
    /// [`Error::BadCommand`] si esta vacio o tiene comillas sin cerrar.
    pub fn parse(command: &str) -> Result<Self> {
        let bad = || Error::BadCommand(command.to_owned());
        let mut words = shell_words::split(command).map_err(|_| bad())?.into_iter();
        let program = words.next().ok_or_else(bad)?;
        Ok(Self {
            program: PathBuf::from(program),
            args: words.collect(),
            env: Vec::new(),
        })
    }
}

/// Entre comillas simples si hace falta (PowerShell las escapa doblandolas, `sh`
/// cerrando y reabriendo).
fn quote(word: &str) -> String {
    let plain = !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./:=@".contains(c));
    if plain {
        return word.to_owned();
    }
    let escaped = if cfg!(windows) {
        word.replace('\'', "''")
    } else {
        word.replace('\'', "'\\''")
    };
    format!("'{escaped}'")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(version: &str, lts: bool) -> Release {
        Release {
            version: version.parse().unwrap(),
            lts: lts.then(|| "Jod".to_owned()),
        }
    }

    fn platform() -> Platform {
        Platform::from_parts("windows", "x86_64").unwrap()
    }

    #[test]
    fn elige_el_lts_mas_reciente_que_cumple_el_minimo() {
        let installed = [
            release("20.18.0", true),
            release("22.11.0", true),
            release("23.3.0", false),
            release("24.1.0", true),
        ];
        assert_eq!(pick_node(&installed), Some(Version::new(24, 1, 0)));
    }

    #[test]
    fn sin_lts_valido_usa_la_mas_reciente() {
        let installed = [release("20.18.0", true), release("23.3.0", false)];
        assert_eq!(pick_node(&installed), Some(Version::new(23, 3, 0)));
    }

    #[test]
    fn node_viejo_no_sirve() {
        assert_eq!(pick_node(&[release("20.18.0", true)]), None);
        assert_eq!(pick_node(&[]), None);
    }

    #[test]
    fn rutas_del_adaptador() {
        let adapter = Adapter::new(PathBuf::from("raiz"));
        assert_eq!(adapter.dir(), Path::new("raiz").join(VERSION));
        let script = adapter.entry_script();
        assert!(script.ends_with(Path::new(
            "node_modules/@agentclientprotocol/claude-agent-acp/dist/index.js"
        )));
        assert!(!adapter.is_installed());
    }

    #[test]
    fn npm_instala_la_version_fijada_en_el_prefijo() {
        let args = npm_install_args(Path::new("tmp"));
        assert_eq!(args[0], "install");
        assert_eq!(args[1], "--prefix");
        assert_eq!(args[2], "tmp");
        assert_eq!(
            args.last().unwrap().to_str().unwrap(),
            format!("{PACKAGE}@{VERSION}")
        );
        assert!(args.iter().any(|a| a == "--omit=dev"));
    }

    #[test]
    fn el_path_del_hijo_empieza_por_el_node_de_forja() {
        let node = NodeRuntime {
            version: Version::new(24, 1, 0),
            dir: PathBuf::from("node-dir"),
            platform: platform(),
        };
        let path = node.child_path();
        let first = std::env::split_paths(&path).next().unwrap();
        assert_eq!(first, PathBuf::from("node-dir"));
        assert_eq!(node.node_binary(), Path::new("node-dir").join("node.exe"));
    }

    #[test]
    fn comando_propio_tiene_prioridad() {
        let config = AgentConfig {
            command: Some("\"C:/mis cosas/agente.exe\" --acp -v".to_owned()),
        };
        let adapter = Adapter::new(PathBuf::from("raiz"));
        let command = AgentCommand::resolve(&config, &adapter, None).unwrap();
        assert_eq!(command.program, PathBuf::from("C:/mis cosas/agente.exe"));
        assert_eq!(command.args, ["--acp", "-v"]);
        assert_eq!(command.env, []);
    }

    #[test]
    fn sin_adaptador_ni_comando_propio_es_error() {
        let adapter = Adapter::new(PathBuf::from("raiz-inexistente"));
        let result = AgentCommand::resolve(&AgentConfig::default(), &adapter, None);
        assert!(matches!(result, Err(Error::NotInstalled)));
    }

    #[test]
    fn comando_vacio_o_mal_cerrado() {
        assert!(matches!(
            AgentCommand::parse("  "),
            Err(Error::BadCommand(_))
        ));
        assert!(matches!(
            AgentCommand::parse("agente \"sin cerrar"),
            Err(Error::BadCommand(_))
        ));
    }

    #[test]
    fn comando_gestionado_lanza_node_con_el_adaptador() {
        let root = std::env::temp_dir().join(format!("forja-agent-test-{}", std::process::id()));
        let adapter = Adapter::new(root.clone());
        let script = adapter.entry_script();
        fs::create_dir_all(script.parent().unwrap()).unwrap();
        fs::write(&script, "").unwrap();
        let node = NodeRuntime {
            version: Version::new(24, 1, 0),
            dir: PathBuf::from("node-dir"),
            platform: platform(),
        };
        let command = AgentCommand::resolve(&AgentConfig::default(), &adapter, Some(&node));
        let _ = fs::remove_dir_all(&root);
        let command = command.unwrap();
        assert_eq!(command.program, node.node_binary());
        assert_eq!(command.args, [script.to_string_lossy()]);
        assert_eq!(command.env[0].0, "PATH");
    }

    #[test]
    fn login_anade_el_login_del_cli_y_rechaza_un_comando_propio() {
        let root = std::env::temp_dir().join(format!("forja-agent-login-{}", std::process::id()));
        let adapter = Adapter::new(root.clone());
        let script = adapter.entry_script();
        fs::create_dir_all(script.parent().unwrap()).unwrap();
        fs::write(&script, "").unwrap();
        let node = NodeRuntime {
            version: Version::new(24, 1, 0),
            dir: PathBuf::from("node-dir"),
            platform: platform(),
        };
        let defaults = AgentConfig::default();
        let claude = AgentCommand::login(&defaults, &adapter, Some(&node), false);
        let console = AgentCommand::login(&defaults, &adapter, Some(&node), true);
        let _ = fs::remove_dir_all(&root);
        assert_eq!(
            claude.unwrap().args[1..],
            ["--cli", "auth", "login", "--claudeai"].map(str::to_owned)
        );
        assert_eq!(console.unwrap().args.last().unwrap(), "--console");

        let custom = AgentConfig {
            command: Some("mi-agente --acp".to_owned()),
        };
        assert!(matches!(
            AgentCommand::login(&custom, &adapter, Some(&node), false),
            Err(Error::BadCommand(_))
        ));
    }

    #[test]
    fn la_linea_de_shell_entrecomilla_lo_necesario() {
        let command = AgentCommand {
            program: PathBuf::from("/opt/node bin/node"),
            args: vec!["it's.js".to_owned(), "--cli".to_owned()],
            env: Vec::new(),
        };
        let line = command.shell_line();
        if cfg!(windows) {
            assert_eq!(line, "& '/opt/node bin/node' 'it''s.js' --cli");
        } else {
            assert_eq!(line, "'/opt/node bin/node' 'it'\\''s.js' --cli");
        }
    }
}
