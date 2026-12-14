//! Binario `forja`: interfaz de linea de comandos.

use std::process::ExitCode;

use clap::{Parser, Subcommand};
use forja_core::accounts::{
    Account, Accounts, CLIENT_ID, DeviceFlow, KeyringStore, Profile, Registry, SCOPES,
};
use forja_core::clone::{Roots, Stage, clone_repo, destination};
use forja_core::repos::{OwnerGroup, OwnerKind, RepoLister, RepoSummary, group_by_owner};
use forja_core::toolchain::node::{Dist, HttpTransport, NodeInstaller, Platform, Spec, Version};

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
}

#[derive(Subcommand)]
enum NodeCommand {
    /// Descarga e instala Node verificando su SHA256 (`lts`, `latest`, `22`, `22.11` o `22.11.0`).
    Install {
        /// Version a instalar.
        spec: Spec,
    },
    /// Lista las versiones instaladas.
    List,
    /// Borra una version instalada.
    Remove {
        /// Version exacta, como `22.11.0`.
        version: Version,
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

async fn clone(
    repo: &str,
    account: Option<String>,
    dest: Option<std::path::PathBuf>,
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

/// Todo el manejo de Node es bloqueante (el cliente HTTP crea su propio runtime),
/// asi que corre en un hilo aparte y no dentro del runtime async.
async fn toolchain(cmd: ToolchainCommand) -> AnyResult<()> {
    tokio::task::spawn_blocking(move || toolchain_blocking(cmd).map_err(|e| e.to_string()))
        .await??;
    Ok(())
}

fn toolchain_blocking(cmd: ToolchainCommand) -> AnyResult<()> {
    let ToolchainCommand::Node(cmd) = cmd;
    let installer = node_installer()?;
    match cmd {
        NodeCommand::Install { spec } => {
            let version = installer.resolve(spec)?;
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
            let versions = installer.installed()?;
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
            installer.uninstall(version)?;
            println!("Node {version} eliminado.");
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
        }) => clone(&repo, account, dest).await,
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
