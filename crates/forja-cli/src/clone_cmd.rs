//! Comando `forja clone` y la instalacion posterior.

use crate::account::open_accounts;
use crate::util::{AnyResult, ask};
use forja_core::accounts::Profile;
use forja_core::clone::{
    InstallPlan, Roots, Stage, clone_repo, destination, plan_install, run_install,
};
use forja_core::toolchain::config::UserConfig;
use forja_core::toolchain::node::{Platform, default_root};
use forja_core::toolchain::pnpm::{self};
use forja_core::toolchain::shim::Roots as ToolRoots;

/// Que hacer con las dependencias tras clonar.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum InstallMode {
    /// Preguntar (o solo informar si no hay terminal).
    Ask,
    /// El usuario lo pidio con `--install`.
    Yes,
    /// El usuario pidio no hacerlo con `--no-install`.
    No,
}

/// Ofrece o corre `pnpm install` en un repo recien clonado. Nunca instala sin que
/// el usuario lo pida (flag o respuesta afirmativa).
pub(crate) fn offer_install(
    target: &std::path::Path,
    profile: Profile,
    mode: InstallMode,
) -> AnyResult<()> {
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

pub(crate) async fn clone(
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
