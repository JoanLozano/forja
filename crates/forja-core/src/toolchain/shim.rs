//! Logica de los shims `node`, `npm` y `npx`: que binario real lanzar en un directorio.
//!
//! Es solo lectura y no usa la red: nunca descarga nada. Si la version necesaria
//! no esta instalada, lo dice y el usuario decide.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};

use directories::ProjectDirs;

use super::config::UserConfig;
use super::node::{Platform, installed_in};
use super::pnpm::{self, PnpmSelection};
use super::project::{Project, detect};
use super::select::{Selection, choose};

/// Errores al preparar el lanzamiento.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// Fallo al leer las declaraciones del repo.
    #[error(transparent)]
    Project(#[from] super::project::Error),
    /// Fallo al listar las versiones instaladas.
    #[error(transparent)]
    Node(#[from] super::node::Error),
    /// No se pudo localizar la carpeta de datos del usuario.
    #[error("no se pudo determinar la carpeta de datos del usuario")]
    NoDataDir,
    /// Fallo al crear los shims.
    #[error("error de E/S en {path}: {source}")]
    Io {
        /// Ruta afectada.
        path: PathBuf,
        /// Error original.
        source: std::io::Error,
    },
}

/// Herramienta que se esta imitando.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    /// `node`.
    Node,
    /// `npm`.
    Npm,
    /// `npx`.
    Npx,
    /// `pnpm`.
    Pnpm,
}

impl Tool {
    /// Reconoce el nombre con el que se invoco el shim (sin `.exe`).
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "node" => Some(Self::Node),
            "npm" => Some(Self::Npm),
            "npx" => Some(Self::Npx),
            "pnpm" => Some(Self::Pnpm),
            _ => None,
        }
    }

    /// Nombres de los shims que Forja instala.
    pub const NAMES: [&'static str; 4] = ["node", "npm", "npx", "pnpm"];
}

/// Carpetas de instalacion de cada herramienta.
#[derive(Debug, Clone, Copy)]
pub struct Roots<'a> {
    /// Instalaciones de Node.
    pub node: &'a Path,
    /// Instalaciones de pnpm.
    pub pnpm: &'a Path,
}

/// Que ejecutar.
#[derive(Debug, Clone, PartialEq)]
pub struct Launch {
    /// Programa a ejecutar: siempre el `node` de Forja.
    pub program: PathBuf,
    /// Argumentos que van antes de los del usuario (el script de `npm`, `npx` o `pnpm`).
    pub prefix_args: Vec<OsString>,
    /// Variables de entorno extra para el proceso (por ejemplo el store de pnpm).
    pub env: Vec<(OsString, OsString)>,
}

/// Resultado de preparar el lanzamiento.
#[derive(Debug, Clone, PartialEq)]
pub struct Prepared {
    /// Lo que declara el repo.
    pub project: Project,
    /// La version elegida y por que.
    pub selection: Selection,
    /// `None` si falta una version necesaria (de Node o, para `pnpm`, de pnpm).
    pub launch: Option<Launch>,
    /// Eleccion de pnpm; solo para [`Tool::Pnpm`].
    pub pnpm: Option<PnpmSelection>,
}

/// Decide que lanzar para `tool` desde `cwd`.
///
/// # Errors
/// [`Error::Project`] si un archivo del repo existe pero no se entiende, y
/// [`Error::Node`] si no se puede leer la carpeta de instalaciones.
pub fn prepare(
    tool: Tool,
    cwd: &Path,
    roots: &Roots<'_>,
    config: &UserConfig,
    platform: Platform,
) -> Result<Prepared, Error> {
    let node_root = roots.node;
    let project = detect(cwd)?;
    let installed = installed_in(node_root, platform)?;
    let project_dir = project.root.clone().unwrap_or_else(|| cwd.to_owned());
    let pin = config.pin_for(&project_dir);
    let user_default = config.default_node();
    let selection = choose(
        project.node.as_ref(),
        pin.as_ref(),
        user_default.as_ref(),
        &installed,
    );
    let pnpm_selection = (tool == Tool::Pnpm).then(|| {
        let versions = pnpm::installed_in(roots.pnpm).unwrap_or_default();
        pnpm::choose(
            project.package_manager.as_ref(),
            config.default_pnpm().as_ref(),
            &versions,
        )
    });
    let launch = selection.version.and_then(|v| {
        let dir = node_root.join(v.to_string());
        let script = |rel: &str| dir.join(rel).into_os_string();
        let (prefix_args, env) = match tool {
            Tool::Node => (Vec::new(), Vec::new()),
            Tool::Npm => (vec![script(platform.npm_cli())], Vec::new()),
            Tool::Npx => (vec![script(platform.npx_cli())], Vec::new()),
            Tool::Pnpm => {
                let pv = pnpm_selection.as_ref()?.version?;
                let env = config
                    .pnpm_store()
                    .map(|s| (OsString::from("npm_config_store_dir"), s.into_os_string()))
                    .into_iter()
                    .collect();
                (
                    vec![pnpm::entry_script(roots.pnpm, pv).into_os_string()],
                    env,
                )
            }
        };
        Some(Launch {
            program: dir.join(platform.node_binary()),
            prefix_args,
            env,
        })
    });
    Ok(Prepared {
        project,
        selection,
        launch,
        pnpm: pnpm_selection,
    })
}

/// Carpeta de los shims: `<datos del usuario>/forja/shims`.
///
/// # Errors
/// [`Error::NoDataDir`] si el sistema no indica la carpeta de datos.
pub fn shims_dir() -> Result<PathBuf, Error> {
    ProjectDirs::from("", "", "forja")
        .map(|d| d.data_dir().join("shims"))
        .ok_or(Error::NoDataDir)
}

/// Copia el binario `forja-shim` como `node`, `npm` y `npx` dentro de `dir`.
/// Devuelve las rutas creadas. Reemplaza shims anteriores de Forja.
///
/// # Errors
/// [`Error::Io`] si no se puede crear la carpeta o copiar el binario.
pub fn install_shims(shim_binary: &Path, dir: &Path) -> Result<Vec<PathBuf>, Error> {
    let io = |path: &Path| {
        let path = path.to_owned();
        move |source| Error::Io { path, source }
    };
    fs::create_dir_all(dir).map_err(io(dir))?;
    let mut created = Vec::new();
    for name in Tool::NAMES {
        let target = dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        // Se reemplaza por si hay un shim antiguo; en Windows no se puede
        // sobrescribir un .exe en uso, y ese error se informa tal cual.
        let _ = fs::remove_file(&target);
        fs::copy(shim_binary, &target).map_err(io(&target))?;
        created.push(target);
    }
    Ok(created)
}

/// Como queda la carpeta de shims respecto al `PATH`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathStatus {
    /// La carpeta de shims no esta en el `PATH`.
    NotInPath,
    /// Esta en el `PATH` y el primer `node` que se encuentra es el shim.
    Active,
    /// Esta en el `PATH`, pero otro `node` va antes y gana.
    Shadowed {
        /// Carpeta del `node` que gana.
        by: PathBuf,
    },
}

fn has_node(dir: &Path) -> bool {
    ["node", "node.exe", "node.cmd"]
        .iter()
        .any(|n| dir.join(n).is_file())
}

/// Revisa si los shims tienen prioridad en `path_var`. No modifica nada.
#[must_use]
pub fn path_status(path_var: &OsStr, shims: &Path) -> PathStatus {
    let same = |a: &Path| {
        if cfg!(windows) {
            a.to_string_lossy()
                .eq_ignore_ascii_case(&shims.to_string_lossy())
        } else {
            a == shims
        }
    };
    let mut seen_shims = false;
    for dir in std::env::split_paths(path_var) {
        if same(&dir) {
            seen_shims = true;
            if has_node(&dir) {
                return PathStatus::Active;
            }
        } else if has_node(&dir) {
            return if seen_shims {
                PathStatus::Active
            } else if std::env::split_paths(path_var).any(|d| same(&d)) {
                PathStatus::Shadowed { by: dir }
            } else {
                PathStatus::NotInPath
            };
        }
    }
    if seen_shims {
        PathStatus::Active
    } else {
        PathStatus::NotInPath
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::toolchain::select::Source;

    fn platform() -> Platform {
        Platform::from_parts("linux", "x86_64").unwrap()
    }

    /// Las carpetas de pnpm se ponen junto a las de Node (en `<raiz>/pnpm`), vacias salvo que se creen.
    fn roots(node: &Path) -> Roots<'_> {
        Roots {
            node,
            pnpm: Box::leak(node.join("_pnpm").into_boxed_path()),
        }
    }

    /// Carpeta de instalaciones con versiones falsas (solo el archivo `bin/node`).
    fn store(versions: &[(&str, Option<&str>)]) -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        for (v, lts) in versions {
            let dir = tmp.path().join(v);
            fs::create_dir_all(dir.join("bin")).unwrap();
            fs::write(dir.join("bin").join("node"), b"x").unwrap();
            let meta = format!(
                "{{\"lts\":{}}}",
                lts.map_or("null".to_owned(), |n| format!("\"{n}\""))
            );
            fs::write(dir.join(".forja.json"), meta).unwrap();
        }
        tmp
    }

    fn repo(files: &[(&str, &str)]) -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join(".git")).unwrap();
        for (name, body) in files {
            fs::write(tmp.path().join(name), body).unwrap();
        }
        tmp
    }

    #[test]
    fn node_runs_the_version_the_repo_declares() {
        let s = store(&[("v20.18.0", Some("iron")), ("v22.11.0", Some("jod"))]);
        let r = repo(&[(".nvmrc", "20")]);
        let p = prepare(
            Tool::Node,
            r.path(),
            &roots(s.path()),
            &UserConfig::default(),
            platform(),
        )
        .unwrap();
        let launch = p.launch.unwrap();
        assert_eq!(launch.program, s.path().join("v20.18.0").join("bin/node"));
        assert_eq!(launch.prefix_args.len(), 0);
        assert!(matches!(p.selection.source, Source::Project(_)));
    }

    #[test]
    fn npm_and_npx_run_their_scripts_through_node() {
        let s = store(&[("v22.11.0", Some("jod"))]);
        let r = repo(&[]);
        let cfg = UserConfig::default();
        let npm = prepare(Tool::Npm, r.path(), &roots(s.path()), &cfg, platform())
            .unwrap()
            .launch
            .unwrap();
        assert!(npm.program.ends_with("bin/node"));
        let script = PathBuf::from(&npm.prefix_args[0]);
        assert!(script.ends_with("lib/node_modules/npm/bin/npm-cli.js"));
        let npx = prepare(Tool::Npx, r.path(), &roots(s.path()), &cfg, platform())
            .unwrap()
            .launch
            .unwrap();
        assert!(PathBuf::from(&npx.prefix_args[0]).ends_with("npx-cli.js"));
    }

    #[test]
    fn undeclared_repo_falls_back_to_lts_and_says_so() {
        let s = store(&[("v22.11.0", Some("jod")), ("v23.1.0", None)]);
        let r = repo(&[]);
        let p = prepare(
            Tool::Node,
            r.path(),
            &roots(s.path()),
            &UserConfig::default(),
            platform(),
        )
        .unwrap();
        assert_eq!(p.selection.source, Source::DefaultLts);
        assert!(
            p.launch
                .unwrap()
                .program
                .starts_with(s.path().join("v22.11.0"))
        );
    }

    #[test]
    fn user_pin_applies_only_when_repo_declares_nothing() {
        let s = store(&[("v20.18.0", Some("iron")), ("v22.11.0", Some("jod"))]);
        let r = repo(&[]);
        let mut cfg = UserConfig::default();
        cfg.set_pin(r.path(), "20").unwrap();
        let p = prepare(Tool::Node, r.path(), &roots(s.path()), &cfg, platform()).unwrap();
        assert_eq!(p.selection.source, Source::Pin);
        assert!(
            p.launch
                .unwrap()
                .program
                .starts_with(s.path().join("v20.18.0"))
        );

        fs::write(r.path().join(".nvmrc"), "22").unwrap();
        let p = prepare(Tool::Node, r.path(), &roots(s.path()), &cfg, platform()).unwrap();
        assert!(matches!(p.selection.source, Source::Project(_)));
        assert!(
            p.launch
                .unwrap()
                .program
                .starts_with(s.path().join("v22.11.0"))
        );
    }

    #[test]
    fn missing_version_gives_no_launch_and_never_substitutes() {
        let s = store(&[("v22.11.0", Some("jod"))]);
        let r = repo(&[(".nvmrc", "18")]);
        let p = prepare(
            Tool::Node,
            r.path(),
            &roots(s.path()),
            &UserConfig::default(),
            platform(),
        )
        .unwrap();
        assert!(p.launch.is_none());
        assert_eq!(p.selection.request.to_string(), "18");
    }

    #[test]
    fn empty_store_gives_no_launch() {
        let s = store(&[]);
        let r = repo(&[]);
        let p = prepare(
            Tool::Node,
            r.path(),
            &roots(s.path()),
            &UserConfig::default(),
            platform(),
        )
        .unwrap();
        assert!(p.launch.is_none());
    }

    fn fake_pnpm(root: &Path, version: &str) {
        let dir = root.join("_pnpm").join(version).join("bin");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("pnpm.cjs"), b"x").unwrap();
    }

    #[test]
    fn pnpm_runs_under_the_projects_node_with_declared_version_and_store() {
        let s = store(&[("v20.18.0", Some("iron")), ("v22.11.0", Some("jod"))]);
        fake_pnpm(s.path(), "v10.4.1");
        fake_pnpm(s.path(), "v10.34.10");
        let r = repo(&[
            (".nvmrc", "20"),
            ("package.json", r#"{"packageManager":"pnpm@10.4.1"}"#),
        ]);
        let mut cfg = UserConfig::default();
        let store_dir = s.path().join("mi-store");
        cfg.set_pnpm_store(&store_dir).unwrap();

        let p = prepare(Tool::Pnpm, r.path(), &roots(s.path()), &cfg, platform()).unwrap();
        let launch = p.launch.unwrap();
        assert!(launch.program.starts_with(s.path().join("v20.18.0")));
        assert!(PathBuf::from(&launch.prefix_args[0]).ends_with("v10.4.1/bin/pnpm.cjs"));
        assert_eq!(
            launch.env,
            [(
                OsString::from("npm_config_store_dir"),
                store_dir.into_os_string()
            )]
        );
    }

    #[test]
    fn pnpm_without_configured_store_passes_no_env_and_missing_pnpm_gives_no_launch() {
        let s = store(&[("v22.11.0", Some("jod"))]);
        let r = repo(&[("package.json", r#"{"packageManager":"pnpm@9.0.0"}"#)]);
        let cfg = UserConfig::default();
        // pnpm 9.0.0 no esta instalado.
        fake_pnpm(s.path(), "v10.4.1");
        let p = prepare(Tool::Pnpm, r.path(), &roots(s.path()), &cfg, platform()).unwrap();
        assert!(p.launch.is_none());
        assert_eq!(p.pnpm.unwrap().wanted, "v9.0.0");

        let r = repo(&[]);
        let p = prepare(Tool::Pnpm, r.path(), &roots(s.path()), &cfg, platform()).unwrap();
        let launch = p.launch.unwrap();
        assert_eq!(launch.env.len(), 0);
    }

    #[test]
    fn install_shims_copies_the_binary_under_each_name() {
        let tmp = tempfile::tempdir().unwrap();
        let bin = tmp.path().join("forja-shim-origen");
        fs::write(&bin, b"binario").unwrap();
        let dir = tmp.path().join("shims");
        let created = install_shims(&bin, &dir).unwrap();
        assert_eq!(created.len(), 4);
        for p in &created {
            assert_eq!(fs::read(p).unwrap(), b"binario");
        }
        // Reinstalar reemplaza sin error.
        assert_eq!(install_shims(&bin, &dir).unwrap().len(), 4);
    }

    fn with_node(dir: &Path) -> PathBuf {
        fs::create_dir_all(dir).unwrap();
        fs::write(
            dir.join(format!("node{}", std::env::consts::EXE_SUFFIX)),
            b"x",
        )
        .unwrap();
        // `has_node` busca tambien el nombre sin extension.
        fs::write(dir.join("node"), b"x").unwrap();
        dir.to_owned()
    }

    #[test]
    fn path_status_tells_who_wins() {
        let tmp = tempfile::tempdir().unwrap();
        let shims = with_node(&tmp.path().join("shims"));
        let other = with_node(&tmp.path().join("otro"));
        let join = |dirs: &[&Path]| std::env::join_paths(dirs.iter().copied()).unwrap();

        assert_eq!(path_status(&join(&[&other]), &shims), PathStatus::NotInPath);
        assert_eq!(
            path_status(&join(&[&shims, &other]), &shims),
            PathStatus::Active
        );
        assert_eq!(
            path_status(&join(&[&other, &shims]), &shims),
            PathStatus::Shadowed { by: other }
        );
    }

    #[test]
    fn only_known_tools_are_recognised() {
        assert_eq!(Tool::from_name("NODE"), Some(Tool::Node));
        assert_eq!(Tool::from_name("npx"), Some(Tool::Npx));
        assert_eq!(Tool::from_name("pnpm"), Some(Tool::Pnpm));
        assert_eq!(Tool::from_name("yarn"), None);
        assert_eq!(Tool::from_name("../node"), None);
    }
}
