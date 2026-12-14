//! Shim multi-llamada: se copia o enlaza como `node`, `npm` y `npx`.
//!
//! Elige la version de Node segun el proyecto actual y lanza el binario real de
//! Forja. No usa la red ni modifica el repo.

use std::io::IsTerminal;
use std::path::Path;
use std::process::{Command, ExitCode};

use forja_core::toolchain::config::UserConfig;
use forja_core::toolchain::node::{Platform, default_root};
use forja_core::toolchain::pnpm::{self, PnpmSource};
use forja_core::toolchain::select::Source;
use forja_core::toolchain::shim::{Roots, Tool, prepare};

fn invoked_name() -> Option<String> {
    let arg0 = std::env::args_os().next()?;
    Path::new(&arg0)
        .file_stem()
        .and_then(|s| s.to_str())
        .map(str::to_owned)
}

fn quiet() -> bool {
    std::env::var_os("FORJA_QUIET").is_some() || !std::io::stderr().is_terminal()
}

fn run() -> Result<ExitCode, String> {
    let name = invoked_name().ok_or("no se pudo determinar el nombre del shim")?;
    let Some(tool) = Tool::from_name(&name) else {
        return Err(format!(
            "`{name}` no es un shim de Forja. Se instala con `forja toolchain shims install` como: {}",
            Tool::NAMES.join(", ")
        ));
    };

    let cwd = std::env::current_dir()
        .map_err(|e| format!("no se pudo leer el directorio actual: {e}"))?;
    let config = match UserConfig::default_path().and_then(|p| UserConfig::load(&p)) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("forja: aviso: se ignora la configuracion de usuario ({e})");
            UserConfig::default()
        }
    };
    let platform = Platform::current().map_err(|e| e.to_string())?;
    let root = default_root().map_err(|e| e.to_string())?;
    let pnpm_root = pnpm::default_root().map_err(|e| e.to_string())?;
    let roots = Roots {
        node: &root,
        pnpm: &pnpm_root,
    };
    let prepared = prepare(tool, &cwd, &roots, &config, platform).map_err(|e| e.to_string())?;

    if tool == Tool::Pnpm
        && let Some(sel) = prepared.pnpm.as_ref()
        && sel.version.is_none()
    {
        let origin = match &sel.source {
            PnpmSource::Project(p) => format!(" (lo pide {})", p.display()),
            PnpmSource::UserDefault => " (version por defecto personal)".to_owned(),
            PnpmSource::HighestInstalled => String::new(),
        };
        return Err(format!(
            "no hay una version de pnpm instalada que cumpla `{}`{origin}.\nInstalala con: forja toolchain pnpm install \"{}\"",
            sel.wanted,
            sel.wanted.trim_start_matches('v')
        ));
    }

    let Some(launch) = prepared.launch else {
        let wanted = prepared.selection.request.to_string();
        let origin = match &prepared.selection.source {
            Source::Project(p) => format!(" (lo pide {})", p.display()),
            Source::Pin => " (fijacion personal)".to_owned(),
            Source::UserDefault => " (version por defecto personal)".to_owned(),
            Source::DefaultLts => " (LTS por defecto)".to_owned(),
        };
        return Err(format!(
            "no hay una version de Node instalada que cumpla `{wanted}`{origin}.\nInstalala con: forja toolchain node install \"{wanted}\""
        ));
    };

    if prepared.selection.source == Source::DefaultLts && !quiet() {
        eprintln!(
            "forja: el proyecto no declara version de Node; se usa la LTS (se puede fijar con `forja toolchain node pin`)."
        );
    }

    let mut command = Command::new(&launch.program);
    command
        .envs(launch.env.iter().map(|(k, v)| (k, v)))
        .args(&launch.prefix_args)
        .args(std::env::args_os().skip(1));
    exec(command)
}

/// En Unix se reemplaza el proceso (senales y terminal intactos).
#[cfg(unix)]
fn exec(mut command: Command) -> Result<ExitCode, String> {
    use std::os::unix::process::CommandExt;
    let err = command.exec();
    Err(format!("no se pudo ejecutar Node: {err}"))
}

/// En Windows se lanza y se espera, devolviendo el mismo codigo de salida.
#[cfg(not(unix))]
fn exec(mut command: Command) -> Result<ExitCode, String> {
    let status = command
        .status()
        .map_err(|e| format!("no se pudo ejecutar Node: {e}"))?;
    match status.code() {
        Some(code) => std::process::exit(code),
        None => Ok(ExitCode::FAILURE),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(msg) => {
            eprintln!("forja: {msg}");
            ExitCode::FAILURE
        }
    }
}
