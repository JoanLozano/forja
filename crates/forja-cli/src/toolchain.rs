//! Comandos de `forja toolchain` (Node, pnpm, shims).

use crate::util::{AnyResult, ask};
use clap::Subcommand;
use forja_core::toolchain::config::UserConfig;
use forja_core::toolchain::node::{
    Dist, HttpTransport, NodeInstaller, Platform, Version, default_root,
};
use forja_core::toolchain::pnpm::{
    self, PnpmInstaller, PnpmSpec, Registry as NpmRegistry, StoreState, classify, query_store_path,
    store_base,
};
use forja_core::toolchain::project::{NodeRequest, detect};
use forja_core::toolchain::select::Source;
use forja_core::toolchain::shim::{
    PathStatus, Roots as ToolRoots, Tool, install_shims, path_status, prepare as prepare_shim,
    shims_dir,
};

#[derive(Subcommand)]
pub(crate) enum ToolchainCommand {
    /// Versiones de Node gestionadas por Forja.
    #[command(subcommand)]
    Node(NodeCommand),
    /// Versiones de pnpm gestionadas por Forja y su store.
    #[command(subcommand)]
    Pnpm(PnpmCommand),
    /// Shims `node`, `npm`, `npx` y `pnpm` que eligen la version segun el proyecto.
    #[command(subcommand)]
    Shims(ShimsCommand),
    /// Muestra que version de Node se usaria en una carpeta, y por que.
    Resolve {
        /// Carpeta a consultar (por defecto, la actual).
        dir: Option<std::path::PathBuf>,
        /// Salida en JSON (para scripts y la UI).
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
pub(crate) enum PnpmCommand {
    /// Descarga e instala pnpm verificando su SHA512 (`latest`, `10`, `10.4` o `10.4.1`).
    Install {
        /// Version a instalar.
        spec: PnpmSpec,
    },
    /// Lista las versiones instaladas.
    List,
    /// Borra una version instalada.
    Remove {
        /// Version exacta, como `10.4.1`.
        version: Version,
    },
    /// Fija la version de pnpm por defecto personal (para repos sin `packageManager`).
    Default {
        /// Version o serie.
        spec: PnpmSpec,
    },
    /// Sin argumentos muestra el store; con una ruta absoluta lo fija para los shims.
    Store {
        /// Carpeta base del store (`pnpm` agrega su propio sufijo de version).
        path: Option<std::path::PathBuf>,
    },
}

#[derive(Subcommand)]
pub(crate) enum ShimsCommand {
    /// Crea los shims y revisa si tienen prioridad en el PATH (no modifica el PATH).
    Install,
}

#[derive(Subcommand)]
pub(crate) enum NodeCommand {
    /// Descarga e instala Node verificando su SHA256 (`lts`, `lts/jod`, `22`, `22.11.0` o un rango como `>=18 <23`).
    Install {
        /// Version a instalar.
        request: NodeRequest,
    },
    /// Lista las versiones instaladas.
    List,
    /// Borra una version instalada.
    Remove {
        /// Version exacta, como `22.11.0`.
        version: Version,
    },
    /// Fija una version para un proyecto sin tocar el repo (solo si el repo no declara una).
    Pin {
        /// Version o rango a usar.
        request: NodeRequest,
        /// Carpeta del proyecto (por defecto, la actual).
        #[arg(long)]
        dir: Option<std::path::PathBuf>,
    },
    /// Quita la fijacion personal de un proyecto.
    Unpin {
        /// Carpeta del proyecto (por defecto, la actual).
        #[arg(long)]
        dir: Option<std::path::PathBuf>,
    },
    /// Fija la version por defecto personal (para repos que no declaran ninguna).
    Default {
        /// Version o rango.
        request: NodeRequest,
    },
}

pub(crate) fn node_installer() -> AnyResult<NodeInstaller<HttpTransport>> {
    Ok(NodeInstaller::new(
        NodeInstaller::<HttpTransport>::default_root()?,
        HttpTransport::new()?,
        Dist::default(),
        Platform::current()?,
    ))
}

/// La carpeta raiz del proyecto que contiene `dir` (la del `.git`), o `dir` misma.
pub(crate) fn project_dir(dir: Option<std::path::PathBuf>) -> AnyResult<std::path::PathBuf> {
    let dir = match dir {
        Some(d) => d,
        None => std::env::current_dir()?,
    };
    let project = detect(&dir)?;
    Ok(project.root.unwrap_or(std::path::absolute(&dir)?))
}

pub(crate) fn describe_source(source: &Source) -> String {
    match source {
        Source::Project(p) => format!("lo declara el repo en {}", p.display()),
        Source::Pin => "fijacion personal para este proyecto".to_owned(),
        Source::UserDefault => "version por defecto personal".to_owned(),
        Source::DefaultLts => "el repo no declara nada: LTS por defecto".to_owned(),
    }
}

pub(crate) fn pnpm_installer() -> AnyResult<PnpmInstaller<HttpTransport>> {
    Ok(PnpmInstaller::new(
        pnpm::default_root()?,
        HttpTransport::new()?,
        NpmRegistry::default(),
    ))
}

pub(crate) fn resolve_cmd(dir: Option<std::path::PathBuf>, json: bool) -> AnyResult<()> {
    let dir = match dir {
        Some(d) => d,
        None => std::env::current_dir()?,
    };
    let config = UserConfig::load(&UserConfig::default_path()?)?;
    let node_root = default_root()?;
    let pnpm_root = pnpm::default_root()?;
    let roots = ToolRoots {
        node: &node_root,
        pnpm: &pnpm_root,
    };
    let prepared = prepare_shim(Tool::Node, &dir, &roots, &config, Platform::current()?)?;
    let sel = &prepared.selection;
    let pnpm_sel = prepare_shim(Tool::Pnpm, &dir, &roots, &config, Platform::current()?)?
        .pnpm
        .ok_or("sin eleccion de pnpm")?;
    if json {
        let out = serde_json::json!({
            "dir": std::path::absolute(&dir)?.display().to_string(),
            "repo_root": prepared.project.root.as_ref().map(|r| r.display().to_string()),
            "node": {
                "requested": sel.request.to_string(),
                "source": describe_source(&sel.source),
                "version": sel.version.map(|v| v.to_string()),
                "installed": prepared.launch.is_some(),
            },
            "package_manager": prepared.project.package_manager.as_ref().map(|pm| {
                serde_json::json!({
                    "name": pm.value.name,
                    "version": pm.value.version,
                    "declared_in": pm.source.display().to_string(),
                })
            }),
            "pnpm": {
                "requested": pnpm_sel.wanted,
                "version": pnpm_sel.version.map(|v| v.to_string()),
            },
        });
        println!("{}", serde_json::to_string_pretty(&out)?);
        return Ok(());
    }
    println!("Carpeta: {}", std::path::absolute(&dir)?.display());
    if let Some(root) = &prepared.project.root {
        println!("Raiz del repo: {}", root.display());
    }
    println!(
        "Node pedido: {} ({})",
        sel.request,
        describe_source(&sel.source)
    );
    match (&sel.version, &prepared.launch) {
        (Some(v), Some(l)) => println!("Se usaria: {v} -> {}", l.program.display()),
        _ => println!(
            "No hay una version instalada que lo cumpla. Instalala con: forja toolchain node install \"{}\"",
            sel.request
        ),
    }
    match &prepared.project.package_manager {
        Some(pm) => println!(
            "Gestor de paquetes declarado: {}@{} ({})",
            pm.value.name,
            pm.value.version,
            pm.source.display()
        ),
        None => println!("Gestor de paquetes declarado: ninguno"),
    }
    match pnpm_sel.version {
        Some(v) => println!("pnpm que se usaria: {v}"),
        None => println!(
            "pnpm pedido: {}. No hay una version instalada que lo cumpla. Instalala con: forja toolchain pnpm install \"{}\"",
            pnpm_sel.wanted,
            pnpm_sel.wanted.trim_start_matches('v')
        ),
    }
    Ok(())
}

pub(crate) fn shims_install() -> AnyResult<()> {
    let exe = std::env::current_exe()?;
    let shim = exe.with_file_name(format!("forja-shim{}", std::env::consts::EXE_SUFFIX));
    if !shim.is_file() {
        return Err(format!(
            "no se encontro {} junto a forja; compilalo con `cargo build -p forja-shim`",
            shim.display()
        )
        .into());
    }
    let dir = shims_dir()?;
    let created = install_shims(&shim, &dir)?;
    println!("Shims creados en {}:", dir.display());
    for p in created {
        println!("  {}", p.display());
    }
    let path_var = std::env::var_os("PATH").unwrap_or_default();
    match path_status(&path_var, &dir) {
        PathStatus::Active => println!("El PATH ya da prioridad a los shims."),
        PathStatus::NotInPath => {
            println!(
                "\nLa carpeta de shims no esta en tu PATH. Forja no modifica el PATH: agregala al principio."
            );
        }
        PathStatus::Shadowed { by } => {
            println!(
                "\nATENCION: otro `node` en {} va antes en el PATH y gana sobre los shims.",
                by.display()
            );
            println!(
                "Pon la carpeta de shims antes que esa en el PATH (en Windows, si esa entrada esta en el PATH del sistema y no del usuario, hace falta editarlo desde ahi)."
            );
        }
    }
    Ok(())
}

/// Todo el manejo de Node es bloqueante (el cliente HTTP crea su propio runtime),
/// asi que corre en un hilo aparte y no dentro del runtime async.
pub(crate) async fn toolchain(cmd: ToolchainCommand) -> AnyResult<()> {
    tokio::task::spawn_blocking(move || toolchain_blocking(cmd).map_err(|e| e.to_string()))
        .await??;
    Ok(())
}

pub(crate) fn toolchain_blocking(cmd: ToolchainCommand) -> AnyResult<()> {
    match cmd {
        ToolchainCommand::Resolve { dir, json } => resolve_cmd(dir, json),
        ToolchainCommand::Shims(ShimsCommand::Install) => shims_install(),
        ToolchainCommand::Node(cmd) => node_command(cmd),
        ToolchainCommand::Pnpm(cmd) => pnpm_command(cmd),
    }
}

/// Primera vez: decide el store de pnpm sin tocar uno que ya exista.
pub(crate) fn first_time_store(version: Version) -> AnyResult<()> {
    let path = UserConfig::default_path()?;
    let mut config = UserConfig::load(&path)?;
    if config.pnpm_store_acknowledged() {
        return Ok(());
    }
    let platform = Platform::current()?;
    let Some(node) = node_installer()?.installed()?.into_iter().max() else {
        println!(
            "\nNo hay Node instalado, asi que no puedo consultar el store de pnpm. Instala uno (`forja toolchain node install lts`) y repite este comando."
        );
        return Ok(());
    };
    let node_bin = default_root()?
        .join(node.to_string())
        .join(platform.node_binary());
    let script = pnpm::entry_script(&pnpm::default_root()?, version);
    let reported = query_store_path(&node_bin, &script, &std::env::current_dir()?)?;
    match classify(None, reported, std::path::Path::exists) {
        StoreState::Existing(found) => {
            println!(
                "\nStore de pnpm existente: {} (se respeta, Forja no lo cambia).",
                found.display()
            );
            config.acknowledge_pnpm_store();
            config.save(&path)?;
        }
        StoreState::Missing(proposed) => {
            let base = store_base(&proposed);
            println!("\nNo hay ningun store de pnpm en este equipo.");
            println!("pnpm lo crearia en: {}", proposed.display());
            if !std::io::IsTerminal::is_terminal(&std::io::stdin()) {
                println!(
                    "Sin terminal no puedo preguntarte. Para fijarlo: forja toolchain pnpm store \"{}\"",
                    base.display()
                );
                return Ok(());
            }
            let answer = ask(&format!(
                "Enter para usar {}, o escribe otra ruta absoluta: ",
                base.display()
            ))?;
            let chosen = if answer.is_empty() {
                base
            } else {
                std::path::PathBuf::from(answer)
            };
            config.set_pnpm_store(&chosen)?;
            config.save(&path)?;
            println!("Store de pnpm fijado en {}.", chosen.display());
        }
        StoreState::Configured(_) => {}
    }
    Ok(())
}

pub(crate) fn pnpm_command(cmd: PnpmCommand) -> AnyResult<()> {
    match cmd {
        PnpmCommand::Install { spec } => {
            let installer = pnpm_installer()?;
            let version = installer.resolve(&spec)?;
            println!("Instalando pnpm {version} (se verifica el SHA512)...");
            let outcome = installer.install(&spec)?;
            if outcome.already_present {
                println!("pnpm {} ya estaba instalado.", outcome.version);
            } else {
                println!(
                    "pnpm {} instalado en {}",
                    outcome.version,
                    outcome.dir.display()
                );
            }
            first_time_store(outcome.version)?;
        }
        PnpmCommand::List => {
            let versions = pnpm_installer()?.installed()?;
            if versions.is_empty() {
                println!(
                    "No hay versiones de pnpm instaladas. Usa `forja toolchain pnpm install latest`."
                );
            }
            for v in versions {
                println!("{v}");
            }
        }
        PnpmCommand::Remove { version } => {
            pnpm_installer()?.uninstall(version)?;
            println!("pnpm {version} eliminado.");
        }
        PnpmCommand::Default { spec } => {
            let path = UserConfig::default_path()?;
            let mut config = UserConfig::load(&path)?;
            config.set_default_pnpm(&spec.to_string())?;
            config.save(&path)?;
            println!("Version por defecto personal: pnpm {spec}.");
        }
        PnpmCommand::Store { path: Some(p) } => {
            let cfg_path = UserConfig::default_path()?;
            let mut config = UserConfig::load(&cfg_path)?;
            config.set_pnpm_store(&p)?;
            config.save(&cfg_path)?;
            println!("Store de pnpm fijado en {}.", p.display());
        }
        PnpmCommand::Store { path: None } => {
            let config = UserConfig::load(&UserConfig::default_path()?)?;
            match config.pnpm_store() {
                Some(p) => println!("Store configurado en Forja: {}", p.display()),
                None if config.pnpm_store_acknowledged() => {
                    println!("Sin store en Forja: pnpm usa el que ya existe en el equipo.");
                }
                None => println!(
                    "Sin store configurado. Se decide al instalar pnpm por primera vez, o con `forja toolchain pnpm store <ruta>`."
                ),
            }
        }
    }
    Ok(())
}

pub(crate) fn node_command(cmd: NodeCommand) -> AnyResult<()> {
    match cmd {
        NodeCommand::Install { request } => {
            let installer = node_installer()?;
            let version = installer.resolve_request(&request)?;
            println!("Instalando Node {version} (se verifica el SHA256)...");
            let outcome = installer.install_version(version)?;
            if outcome.already_present {
                println!("Node {} ya estaba instalado.", outcome.version);
            } else {
                println!(
                    "Node {} instalado en {}",
                    outcome.version,
                    outcome.dir.display()
                );
            }
        }
        NodeCommand::List => {
            let versions = node_installer()?.installed()?;
            if versions.is_empty() {
                println!(
                    "No hay versiones de Node instaladas. Usa `forja toolchain node install lts`."
                );
            }
            for v in versions {
                println!("{v}");
            }
        }
        NodeCommand::Remove { version } => {
            node_installer()?.uninstall(version)?;
            println!("Node {version} eliminado.");
        }
        NodeCommand::Pin { request, dir } => {
            let project = project_dir(dir)?;
            let path = UserConfig::default_path()?;
            let mut config = UserConfig::load(&path)?;
            config.set_pin(&project, &request.to_string())?;
            config.save(&path)?;
            println!(
                "Fijado Node {request} para {} (solo si el repo no declara version).",
                project.display()
            );
        }
        NodeCommand::Unpin { dir } => {
            let project = project_dir(dir)?;
            let path = UserConfig::default_path()?;
            let mut config = UserConfig::load(&path)?;
            if config.clear_pin(&project) {
                config.save(&path)?;
                println!("Fijacion quitada para {}.", project.display());
            } else {
                println!("No habia fijacion para {}.", project.display());
            }
        }
        NodeCommand::Default { request } => {
            let path = UserConfig::default_path()?;
            let mut config = UserConfig::load(&path)?;
            config.set_default_node(&request.to_string())?;
            config.save(&path)?;
            println!("Version por defecto personal: Node {request}.");
        }
    }
    Ok(())
}
