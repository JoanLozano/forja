//! Instalacion de dependencias tras clonar. Solo con aprobacion del usuario.
//!
//! Este modulo decide *que* se correria y lo ejecuta con el `pnpm` y el Node que
//! elegirian los shims. Quien lo llama (CLI o UI) es quien pide la aprobacion.

use std::path::Path;
use std::process::{Command, ExitStatus};

use crate::toolchain::config::UserConfig;
use crate::toolchain::node::Platform;
use crate::toolchain::pnpm::PnpmSource;
use crate::toolchain::project::detect;
use crate::toolchain::shim::{Launch, Roots, Tool, prepare};

/// Lo que se haria en un repo recien clonado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallPlan {
    /// No hay `package.json` en la raiz: no hay nada que instalar.
    NothingToInstall,
    /// El repo usa otro gestor; Forja solo instala con pnpm.
    UnsupportedManager {
        /// Gestor detectado, como `yarn` o `npm`.
        manager: String,
    },
    /// `pnpm install`.
    Pnpm {
        /// `true` si hay `pnpm-lock.yaml`: se usa `--frozen-lockfile` y no se reescribe.
        frozen: bool,
    },
}

/// Errores al instalar.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum InstallError {
    /// No se pudo leer el proyecto.
    #[error(transparent)]
    Project(#[from] crate::toolchain::project::Error),
    /// Fallo al elegir la version de Node o pnpm.
    #[error(transparent)]
    Shim(#[from] crate::toolchain::shim::Error),
    /// Falta una version que Forja no instala sola.
    #[error("{0}")]
    Missing(String),
    /// No se pudo lanzar el proceso.
    #[error("no se pudo ejecutar pnpm: {0}")]
    Spawn(#[from] std::io::Error),
}

const OTHER_LOCKFILES: [(&str, &str); 4] = [
    ("package-lock.json", "npm"),
    ("npm-shrinkwrap.json", "npm"),
    ("yarn.lock", "yarn"),
    ("bun.lockb", "bun"),
];

/// Decide que hacer en `repo`, sin ejecutar nada ni escribir nada.
///
/// # Errors
/// [`InstallError::Project`] si `package.json` no se puede leer.
pub fn plan_install(repo: &Path) -> Result<InstallPlan, InstallError> {
    if !repo.join("package.json").is_file() {
        return Ok(InstallPlan::NothingToInstall);
    }
    let declared = detect(repo)?.package_manager;
    if let Some(d) = declared.as_ref().filter(|d| d.value.name != "pnpm") {
        return Ok(InstallPlan::UnsupportedManager {
            manager: d.value.name.clone(),
        });
    }
    let has_pnpm_lock = repo.join("pnpm-lock.yaml").is_file();
    if declared.is_none() && !has_pnpm_lock {
        for (file, manager) in OTHER_LOCKFILES {
            if repo.join(file).is_file() {
                return Ok(InstallPlan::UnsupportedManager {
                    manager: manager.to_owned(),
                });
            }
        }
    }
    Ok(InstallPlan::Pnpm {
        frozen: has_pnpm_lock,
    })
}

/// Arma el comando `pnpm install` (no lo ejecuta).
#[must_use]
pub fn build_command(launch: &Launch, repo: &Path, frozen: bool) -> Command {
    let mut cmd = Command::new(&launch.program);
    cmd.args(&launch.prefix_args).arg("install");
    if frozen {
        cmd.arg("--frozen-lockfile");
    }
    cmd.envs(launch.env.iter().map(|(k, v)| (k, v)))
        .current_dir(repo);
    cmd
}

/// Corre `pnpm install` en `repo` con el `pnpm` y el Node que elegirian los
/// shims. La salida va directo a la terminal. No descarga Node ni pnpm.
///
/// # Errors
/// [`InstallError::Missing`] si falta una version (con la orden para instalarla),
/// o errores al lanzar el proceso.
pub fn run_install(
    repo: &Path,
    frozen: bool,
    roots: &Roots<'_>,
    config: &UserConfig,
    platform: Platform,
) -> Result<ExitStatus, InstallError> {
    let prepared = prepare(Tool::Pnpm, repo, roots, config, platform)?;
    let Some(launch) = prepared.launch else {
        let missing = match prepared.pnpm.as_ref().filter(|p| p.version.is_none()) {
            Some(sel) => {
                let origin = match &sel.source {
                    PnpmSource::Project(_) => " (lo pide el repo)",
                    PnpmSource::UserDefault => " (version por defecto personal)",
                    PnpmSource::HighestInstalled => "",
                };
                format!(
                    "no hay una version de pnpm que cumpla `{}`{origin}. Instalala con: forja toolchain pnpm install \"{}\"",
                    sel.wanted,
                    sel.wanted.trim_start_matches('v')
                )
            }
            None => format!(
                "no hay una version de Node instalada que cumpla `{}`. Instalala con: forja toolchain node install \"{}\"",
                prepared.selection.request, prepared.selection.request
            ),
        };
        return Err(InstallError::Missing(missing));
    };
    Ok(build_command(&launch, repo, frozen).status()?)
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::fs;

    use super::*;

    fn repo(files: &[(&str, &str)]) -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join(".git")).unwrap();
        for (name, body) in files {
            fs::write(tmp.path().join(name), body).unwrap();
        }
        tmp
    }

    fn plan(files: &[(&str, &str)]) -> InstallPlan {
        plan_install(repo(files).path()).unwrap()
    }

    const PKG: (&str, &str) = ("package.json", "{}");

    #[test]
    fn no_package_json_means_nothing_to_install() {
        assert_eq!(plan(&[("README.md", "x")]), InstallPlan::NothingToInstall);
    }

    #[test]
    fn pnpm_lockfile_means_frozen_install() {
        assert_eq!(
            plan(&[PKG, ("pnpm-lock.yaml", "")]),
            InstallPlan::Pnpm { frozen: true }
        );
    }

    #[test]
    fn no_lockfile_and_no_declaration_offers_plain_pnpm() {
        assert_eq!(plan(&[PKG]), InstallPlan::Pnpm { frozen: false });
    }

    #[test]
    fn other_managers_are_reported_and_never_installed() {
        let unsupported = |m: &str| InstallPlan::UnsupportedManager {
            manager: m.to_owned(),
        };
        assert_eq!(plan(&[PKG, ("yarn.lock", "")]), unsupported("yarn"));
        assert_eq!(
            plan(&[PKG, ("package-lock.json", "{}")]),
            unsupported("npm")
        );
        assert_eq!(
            plan(&[("package.json", r#"{"packageManager":"yarn@4.5.1"}"#)]),
            unsupported("yarn")
        );
    }

    #[test]
    fn declared_pnpm_wins_over_a_stray_foreign_lockfile() {
        let p = plan(&[
            ("package.json", r#"{"packageManager":"pnpm@10.4.1"}"#),
            ("package-lock.json", "{}"),
        ]);
        assert_eq!(p, InstallPlan::Pnpm { frozen: false });
    }

    #[test]
    fn planning_writes_nothing() {
        let r = repo(&[PKG, ("pnpm-lock.yaml", "")]);
        let count = || fs::read_dir(r.path()).unwrap().count();
        let before = count();
        plan_install(r.path()).unwrap();
        assert_eq!(count(), before);
    }

    #[test]
    fn command_has_expected_args_env_and_cwd() {
        let launch = Launch {
            program: "node".into(),
            prefix_args: vec!["pnpm.cjs".into()],
            env: vec![("npm_config_store_dir".into(), "/s".into())],
        };
        let r = repo(&[]);
        let cmd = build_command(&launch, r.path(), true);
        let args: Vec<_> = cmd.get_args().collect();
        assert_eq!(args, ["pnpm.cjs", "install", "--frozen-lockfile"]);
        assert_eq!(cmd.get_current_dir(), Some(r.path()));
        let envs: Vec<_> = cmd.get_envs().collect();
        assert_eq!(envs.len(), 1);
        assert_eq!(envs[0].0, OsString::from("npm_config_store_dir"));

        let plain = build_command(&launch, r.path(), false);
        assert_eq!(plain.get_args().count(), 2);
    }
}
