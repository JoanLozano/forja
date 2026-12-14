//! Comandos de cuentas.

use crate::util::AnyResult;
use clap::Subcommand;
use forja_core::accounts::{
    Account, Accounts, CLIENT_ID, DeviceFlow, KeyringStore, Profile, Registry, SCOPES,
};

#[derive(Subcommand)]
pub(crate) enum AccountCommand {
    /// Agrega una cuenta con el flujo de dispositivo de GitHub.
    Add {
        /// Perfil de la cuenta: `work` o `personal`.
        #[arg(long, value_parser = clap::value_parser!(Profile))]
        profile: Profile,
    },
    /// Lista las cuentas registradas.
    List {
        /// Salida en JSON (para scripts y la UI).
        #[arg(long)]
        json: bool,
    },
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

pub(crate) fn open_accounts() -> AnyResult<Accounts<KeyringStore>> {
    Ok(Accounts::open(Registry::default_path()?, KeyringStore)?)
}

pub(crate) async fn account(cmd: AccountCommand) -> AnyResult<()> {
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
        AccountCommand::List { json } => {
            let accounts = open_accounts()?;
            let active = accounts.active().map(|a| a.login.clone());
            if json {
                let list: Vec<_> = accounts
                    .list()
                    .iter()
                    .map(|a| {
                        serde_json::json!({
                            "login": a.login,
                            "profile": a.profile.to_string(),
                            "host": a.host,
                            "active": active.as_deref() == Some(a.login.as_str()),
                        })
                    })
                    .collect();
                println!("{}", serde_json::to_string_pretty(&list)?);
                return Ok(());
            }
            if accounts.list().is_empty() {
                println!("No hay cuentas. Usa `forja account add --profile work|personal`.");
            }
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
