//! Binario `forja`: interfaz de linea de comandos.

use std::process::ExitCode;

use clap::{Parser, Subcommand};
use forja_core::accounts::{
    Account, Accounts, CLIENT_ID, DeviceFlow, KeyringStore, Profile, Registry, SCOPES,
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

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Some(Command::Version) | None => {
            println!("forja {}", forja_core::version());
            Ok(())
        }
        Some(Command::Account(cmd)) => account(cmd).await,
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
