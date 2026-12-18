//! Binario `forja`: interfaz de linea de comandos.

mod account;
mod agent;
mod clone_cmd;
mod ports;
mod repos;
mod toolchain;
mod util;

use std::process::ExitCode;

use clap::{Parser, Subcommand};

use crate::account::{AccountCommand, account};
use crate::agent::{AgentCommand, agent_cmd};
use crate::clone_cmd::{InstallMode, clone};
use crate::ports::{PortsArgs, ports};
use crate::repos::repos;
use crate::toolchain::{ToolchainCommand, toolchain};

/// Editor y cliente de GitHub ligero, agentico y de codigo abierto.
#[derive(Parser)]
#[command(name = "forja", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Muestra la version del CLI y del nucleo.
    Version,
    /// Administra las cuentas de GitHub.
    #[command(subcommand)]
    Account(AccountCommand),
    #[command(
        after_help = "Ejemplos:\n  forja clone JoanLozano/forja\n  forja clone mi-org/api --account trabajo --no-install\n  forja clone mi-org/api --install"
    )]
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
    #[command(
        after_help = "Ejemplos:\n  forja toolchain node install lts\n  forja toolchain pnpm install 10\n  forja toolchain shims install\n  forja toolchain resolve ~/work/org/repo --json"
    )]
    /// Administra el toolchain que gestiona Forja.
    #[command(subcommand)]
    Toolchain(ToolchainCommand),
    #[command(
        after_help = "Ejemplos:\n  forja repos\n  forja repos --org mi-org\n  forja repos --all-accounts --json"
    )]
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
        /// Salida en JSON (para scripts y la UI).
        #[arg(long)]
        json: bool,
    },
    #[command(
        after_help = "Ejemplos:\n  forja ports\n  forja ports --port 3000\n  forja ports --all --json\n  forja ports kill 3000\n  forja ports kill 5173 --pid 1234 --yes"
    )]
    /// Lista los puertos abiertos y cierra el proceso que ocupa uno.
    Ports(PortsArgs),
    #[command(
        after_help = "Ejemplos:\n  forja agent install\n  forja agent status --json\n  forja agent login\n  forja agent prompt \"explica este repo\" --dir ~/personal/forja"
    )]
    /// Agente de codigo (Claude Code por ACP).
    #[command(subcommand)]
    Agent(AgentCommand),
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Some(Command::Version) | None => {
            println!(
                "forja {} (nucleo {})",
                env!("CARGO_PKG_VERSION"),
                forja_core::version()
            );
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
            json,
        }) => repos(account, org, all_accounts, json).await,
        Some(Command::Ports(args)) => ports(&args),
        Some(Command::Agent(cmd)) => agent_cmd(cmd).await,
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
