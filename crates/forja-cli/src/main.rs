//! Binario `forja`: interfaz de linea de comandos.

use std::process::ExitCode;

use clap::{Parser, Subcommand};
use forja_core::accounts::{
    Account, Accounts, CLIENT_ID, DeviceFlow, KeyringStore, Profile, Registry, SCOPES,
};
use forja_core::clone::{
    InstallPlan, Roots, Stage, clone_repo, destination, plan_install, run_install,
};
use forja_core::repos::{OwnerGroup, OwnerKind, RepoLister, RepoSummary, group_by_owner};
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

/// Editor y cliente de GitHub ligero, agentico y de codigo abierto.
#[derive(Parser)]
#[command(name = "forja", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Muestra la version del nucleo.
    Version,
    /// Administra las cuentas de GitHub.
    #[command(subcommand)]
    Account(AccountCommand),
    /// Clona un repo a `~/work/<dueño>/<repo>` o `~/personal/<repo>` segun el perfil de la cuenta.
    Clone {
        /// Repo a clonar, como `dueño/repo`.
        repo: String,
        /// Cuenta a usar (por defecto, la activa).
        #[arg(long)]
        account: Option<String>,
        /// Carpeta base que contiene `work/` y `personal/` (por defecto, tu carpeta personal).
        #[arg(long)]
        dest: Option<std::path::PathBuf>,
        /// Corre `pnpm install` al terminar, sin preguntar.
        #[arg(long, conflicts_with = "no_install")]
        install: bool,
        /// No ofrece ni corre `pnpm install`.
        #[arg(long)]
        no_install: bool,
    },
    /// Administra el toolchain que gestiona Forja.
    #[command(subcommand)]
    Toolchain(ToolchainCommand),
    /// Lista los repos de una cuenta, agrupados por propietario.
    Repos {
        /// Cuenta a consultar (por defecto, la activa).
        #[arg(long, conflicts_with = "all_accounts")]
        account: Option<String>,
        /// Muestra solo los repos de esta organizacion o usuario.
        #[arg(long)]
        org: Option<String>,
        /// Recorre todas las cuentas registradas.
        #[arg(long)]
        all_accounts: bool,
    },
}

#[derive(Subcommand)]
enum ToolchainCommand {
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
    },
}

#[derive(Subcommand)]
enum PnpmCommand {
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
enum ShimsCommand {
    /// Crea los shims y revisa si tienen prioridad en el PATH (no modifica el PATH).
    Install,
}

#[derive(Subcommand)]
enum NodeCommand {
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

#[derive(Subcommand)]
enum AccountCommand {
    /// Agrega una cuenta con el flujo de dispositivo de GitHub.
    Add {
        /// Perfil de la cuenta: `work` o `personal`.
        #[arg(long, value_parser = clap::value_parser!(Profile))]
        profile: Profile,
    },
    /// Lista las cuentas registradas.
    List,
    /// Quita una cuenta y borra su token del llavero.
    Remove {
        /// Usuario de GitHub.
        login: String,
    },
    /// Cambia la cuenta activa.
    Use {
        /// Usuario de GitHub.
        login: String,
    },
}

type AnyResult<T> = Result<T, Box<dyn std::error::Error>>;

fn open_accounts() -> AnyResult<Accounts<KeyringStore>> {
    Ok(Accounts::open(Registry::default_path()?, KeyringStore)?)
}

async fn account(cmd: AccountCommand) -> AnyResult<()> {
    match cmd {
        AccountCommand::Add { profile } => {
            let mut accounts = open_accounts()?;
            let flow = DeviceFlow::start(CLIENT_ID, &SCOPES).await?;
            println!(
                "Abre {} e ingresa el codigo: {}",
                flow.verification_uri(),
                flow.user_code()
            );
            println!("Esperando la autorizacion...");
            let (token, who) = flow.finish().await?;
            accounts.add(&Account::new(&who.login, who.id, profile), &token)?;
            println!("Cuenta `{}` agregada ({profile}).", who.login);
        }
        AccountCommand::List => {
            let accounts = open_accounts()?;
            if accounts.list().is_empty() {
                println!("No hay cuentas. Usa `forja account add --profile work|personal`.");
            }
            let active = accounts.active().map(|a| a.login.clone());
            for a in accounts.list() {
                let mark = if active.as_deref() == Some(a.login.as_str()) {
                    "*"
                } else {
                    " "
                };
                println!("{mark} {} ({}) [{}]", a.login, a.profile, a.host);
            }
        }
        AccountCommand::Remove { login } => {
            open_accounts()?.remove(&login)?;
            println!("Cuenta `{login}` eliminada.");
        }
        AccountCommand::Use { login } => {
            open_accounts()?.set_active(&login)?;
            println!("Cuenta activa: `{login}`.");
        }
    }
    Ok(())
}

/// Que hacer con las dependencias tras clonar.
#[derive(Clone, Copy, PartialEq, Eq)]
enum InstallMode {
    /// Preguntar (o solo informar si no hay terminal).
    Ask,
    /// El usuario lo pidio con `--install`.
    Yes,
    /// El usuario pidio no hacerlo con `--no-install`.
    No,
}

/// Ofrece o corre `pnpm install` en un repo recien clonado. Nunca instala sin que
/// el usuario lo pida (flag o respuesta afirmativa).
fn offer_install(target: &std::path::Path, profile: Profile, mode: InstallMode) -> AnyResult<()> {
    let frozen = match plan_install(target)? {
        InstallPlan::NothingToInstall => return Ok(()),
        InstallPlan::UnsupportedManager { manager } => {
            println!(
                "El repo usa {manager}; Forja solo instala dependencias con pnpm, asi que no se instala nada."
            );
            return Ok(());
        }
        InstallPlan::Pnpm { frozen } => frozen,
    };
    let command = format!(
        "cd \"{}\" && pnpm install{}",
        target.display(),
        if frozen { " --frozen-lockfile" } else { "" }
    );
    match mode {
        InstallMode::No => return Ok(()),
        InstallMode::Yes => {}
        InstallMode::Ask => {
            if !std::io::IsTerminal::is_terminal(&std::io::stdin()) {
                println!("\nPara instalar las dependencias: {command}");
                return Ok(());
            }
            let is_work = profile == Profile::Work;
            println!(
                "\nEl repo tiene package.json. `pnpm install` descarga dependencias y puede ejecutar sus scripts de instalacion."
            );
            if is_work {
                println!(
                    "ATENCION: es un repo de trabajo; esto lo modifica (node_modules y quiza el lockfile)."
                );
            }
            if !frozen {
                println!("No hay pnpm-lock.yaml: pnpm lo creara.");
            }
            let hint = if is_work { "s/N" } else { "S/n" };
            let answer = ask(&format!(
                "¿Ejecutar `pnpm install` en {}? [{hint}] ",
                target.display()
            ))?;
            let yes = match answer.to_lowercase().as_str() {
                "" => !is_work,
                "s" | "si" | "sí" | "y" | "yes" => true,
                _ => false,
            };
            if !yes {
                println!("No se instalo nada. Cuando quieras: {command}");
                return Ok(());
            }
        }
    }
    let node_root = default_root()?;
    let pnpm_root = pnpm::default_root()?;
    let roots = ToolRoots {
        node: &node_root,
        pnpm: &pnpm_root,
    };
    let config = UserConfig::load(&UserConfig::default_path()?)?;
    println!("Ejecutando pnpm install...");
    let status = run_install(target, frozen, &roots, &config, Platform::current()?)?;
    if !status.success() {
        return Err(format!("pnpm install termino con error ({status})").into());
    }
    println!("Dependencias instaladas. Cambios en el repo (nada se confirma):");
    match std::process::Command::new("git")
        .args(["status", "--short"])
        .current_dir(target)
        .output()
    {
        Ok(out) if out.status.success() => {
            let text = String::from_utf8_lossy(&out.stdout);
            if text.trim().is_empty() {
                println!("  (ninguno)");
            }
            for line in text.lines() {
                println!("  {line}");
            }
        }
        _ => println!("  (git no esta disponible para mostrarlos)"),
    }
    Ok(())
}

async fn clone(
    repo: &str,
    account: Option<String>,
    dest: Option<std::path::PathBuf>,
    mode: InstallMode,
) -> AnyResult<()> {
    let (owner, name) = repo
        .split_once('/')
        .filter(|(o, n)| !o.is_empty() && !n.is_empty() && !n.contains('/'))
        .ok_or("el repo debe tener la forma `dueño/repo`")?;
    let name = name.strip_suffix(".git").unwrap_or(name);

    let accounts = open_accounts()?;
    let acct = match account {
        Some(login) => accounts
            .list()
            .iter()
            .find(|a| a.login.eq_ignore_ascii_case(&login))
            .ok_or_else(|| format!("la cuenta `{login}` no existe"))?,
        None => accounts
            .active()
            .ok_or("no hay cuentas; usa `forja account add --profile work|personal`")?,
    };
    let roots = match dest {
        Some(base) => Roots::under(&base),
        None => Roots::from_home()?,
    };
    let target = destination(&roots, acct.profile, owner, name)?;
    let token = accounts.token(&acct.login)?;
    let url = format!("https://github.com/{owner}/{name}.git");

    println!(
        "Clonando {owner}/{name} con la cuenta `{}` ({}) en {}",
        acct.login,
        acct.profile,
        target.display()
    );
    let shown = target.clone();
    tokio::task::spawn_blocking(move || {
        clone_repo(&url, &shown, Some(&token), |stage| match stage {
            Stage::Fetching => println!("  descargando..."),
            Stage::CheckingOut => println!("  extrayendo archivos..."),
        })
    })
    .await??;
    println!("Listo: {}", target.display());
    let profile = acct.profile;
    // Instalar corre procesos bloqueantes y puede preguntar por la terminal.
    tokio::task::spawn_blocking(move || {
        offer_install(&target, profile, mode).map_err(|e| e.to_string())
    })
    .await??;
    Ok(())
}

fn node_installer() -> AnyResult<NodeInstaller<HttpTransport>> {
    Ok(NodeInstaller::new(
        NodeInstaller::<HttpTransport>::default_root()?,
        HttpTransport::new()?,
        Dist::default(),
        Platform::current()?,
    ))
}

/// La carpeta raiz del proyecto que contiene `dir` (la del `.git`), o `dir` misma.
fn project_dir(dir: Option<std::path::PathBuf>) -> AnyResult<std::path::PathBuf> {
    let dir = match dir {
        Some(d) => d,
        None => std::env::current_dir()?,
    };
    let project = detect(&dir)?;
    Ok(project.root.unwrap_or(std::path::absolute(&dir)?))
}

fn describe_source(source: &Source) -> String {
    match source {
        Source::Project(p) => format!("lo declara el repo en {}", p.display()),
        Source::Pin => "fijacion personal para este proyecto".to_owned(),
        Source::UserDefault => "version por defecto personal".to_owned(),
        Source::DefaultLts => "el repo no declara nada: LTS por defecto".to_owned(),
    }
}

fn pnpm_installer() -> AnyResult<PnpmInstaller<HttpTransport>> {
    Ok(PnpmInstaller::new(
        pnpm::default_root()?,
        HttpTransport::new()?,
        NpmRegistry::default(),
    ))
}

fn resolve_cmd(dir: Option<std::path::PathBuf>) -> AnyResult<()> {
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
    let pnpm_sel = prepare_shim(Tool::Pnpm, &dir, &roots, &config, Platform::current()?)?
        .pnpm
        .ok_or("sin eleccion de pnpm")?;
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

fn shims_install() -> AnyResult<()> {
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
async fn toolchain(cmd: ToolchainCommand) -> AnyResult<()> {
    tokio::task::spawn_blocking(move || toolchain_blocking(cmd).map_err(|e| e.to_string()))
        .await??;
    Ok(())
}

fn toolchain_blocking(cmd: ToolchainCommand) -> AnyResult<()> {
    match cmd {
        ToolchainCommand::Resolve { dir } => resolve_cmd(dir),
        ToolchainCommand::Shims(ShimsCommand::Install) => shims_install(),
        ToolchainCommand::Node(cmd) => node_command(cmd),
        ToolchainCommand::Pnpm(cmd) => pnpm_command(cmd),
    }
}

/// Pregunta en la terminal; devuelve la respuesta sin espacios (vacia = Enter).
fn ask(prompt: &str) -> AnyResult<String> {
    use std::io::Write as _;
    print!("{prompt}");
    std::io::stdout().flush()?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    Ok(line.trim().to_owned())
}

/// Primera vez: decide el store de pnpm sin tocar uno que ya exista.
fn first_time_store(version: Version) -> AnyResult<()> {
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

fn pnpm_command(cmd: PnpmCommand) -> AnyResult<()> {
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

fn node_command(cmd: NodeCommand) -> AnyResult<()> {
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

fn print_repo(r: &RepoSummary) {
    let mut tags = Vec::new();
    if r.private {
        tags.push("privado");
    }
    if r.fork {
        tags.push("fork");
    }
    if r.archived {
        tags.push("archivado");
    }
    let tags = if tags.is_empty() {
        String::new()
    } else {
        format!(" [{}]", tags.join(", "))
    };
    let desc = r.description.as_deref().unwrap_or("");
    println!("    {}{tags} {desc}", r.name);
}

fn print_group(g: &OwnerGroup) {
    let kind = match g.kind {
        OwnerKind::Personal => "personal",
        OwnerKind::Organization => "organizacion",
        OwnerKind::Collaborator => "colaboracion",
    };
    println!("  {} ({kind}, {} repos)", g.owner, g.repos.len());
    for r in &g.repos {
        print_repo(r);
    }
}

async fn repos(account: Option<String>, org: Option<String>, all: bool) -> AnyResult<()> {
    let accounts = open_accounts()?;
    let logins: Vec<String> = if all {
        accounts.list().iter().map(|a| a.login.clone()).collect()
    } else if let Some(login) = account {
        vec![login]
    } else {
        let active = accounts
            .active()
            .ok_or("no hay cuentas; usa `forja account add --profile work|personal`")?;
        vec![active.login.clone()]
    };
    if logins.is_empty() {
        return Err("no hay cuentas registradas".into());
    }

    let mut failed = false;
    for login in &logins {
        println!("{login}");
        let result = async {
            let lister = RepoLister::new(&accounts.token(login)?)?;
            Ok::<_, Box<dyn std::error::Error>>(lister.list().await?)
        }
        .await;
        match result {
            Ok(list) => {
                let groups = group_by_owner(list, login);
                let mut shown = 0;
                for g in groups.iter().filter(|g| {
                    org.as_deref()
                        .is_none_or(|o| g.owner.eq_ignore_ascii_case(o))
                }) {
                    print_group(g);
                    shown += 1;
                }
                if shown == 0 {
                    println!("  (sin repos para mostrar)");
                }
            }
            Err(e) => {
                eprintln!("  error: {e}");
                failed = true;
            }
        }
    }
    println!(
        "Si falta una organizacion, puede que restrinja OAuth Apps de terceros: pide a un admin que apruebe Forja."
    );
    if failed {
        return Err("no se pudieron listar los repos de alguna cuenta".into());
    }
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Some(Command::Version) | None => {
            println!("forja {}", forja_core::version());
            Ok(())
        }
        Some(Command::Account(cmd)) => account(cmd).await,
        Some(Command::Toolchain(cmd)) => toolchain(cmd).await,
        Some(Command::Clone {
            repo,
            account,
            dest,
            install,
            no_install,
        }) => {
            let mode = match (install, no_install) {
                (true, _) => InstallMode::Yes,
                (_, true) => InstallMode::No,
                _ => InstallMode::Ask,
            };
            clone(&repo, account, dest, mode).await
        }
        Some(Command::Repos {
            account,
            org,
            all_accounts,
        }) => repos(account, org, all_accounts).await,
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
