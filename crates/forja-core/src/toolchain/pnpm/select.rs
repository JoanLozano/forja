//! Eleccion de la version de pnpm para un proyecto.

use std::path::PathBuf;

use super::PnpmSpec;
use crate::toolchain::node::Version;
use crate::toolchain::project::{Declared, PackageManager};

/// De donde salio la version de pnpm.
#[derive(Debug, Clone, PartialEq)]
pub enum PnpmSource {
    /// La declara el repo en `packageManager` (este archivo).
    Project(PathBuf),
    /// La version por defecto personal.
    UserDefault,
    /// El repo no declara nada: se usa la mas alta instalada.
    HighestInstalled,
}

/// Resultado de la eleccion.
#[derive(Debug, Clone, PartialEq)]
pub struct PnpmSelection {
    /// Lo que se pidio, en texto (para mensajes).
    pub wanted: String,
    /// De donde salio.
    pub source: PnpmSource,
    /// La version instalada que lo cumple; `None` si hay que instalarla.
    pub version: Option<Version>,
    /// Gestor distinto de pnpm declarado por el repo (por ejemplo `yarn@4.5.1`), si lo hay.
    pub other_manager: Option<String>,
}

/// Aplica la precedencia: `packageManager` del repo, luego tu version por defecto
/// y por ultimo la mas alta instalada. Nunca usa la red.
#[must_use]
pub fn choose(
    declared: Option<&Declared<PackageManager>>,
    user_default: Option<&PnpmSpec>,
    installed: &[Version],
) -> PnpmSelection {
    let other_manager = declared
        .filter(|d| d.value.name != "pnpm")
        .map(|d| format!("{}@{}", d.value.name, d.value.version));
    let pnpm_decl = declared.filter(|d| d.value.name == "pnpm");

    if let Some(d) = pnpm_decl
        && let Ok(v) = d.value.version.parse::<Version>()
    {
        return PnpmSelection {
            wanted: v.to_string(),
            source: PnpmSource::Project(d.source.clone()),
            version: installed.iter().copied().find(|i| *i == v),
            other_manager,
        };
    }
    if let Some(spec) = user_default {
        let version = match spec {
            PnpmSpec::Latest => installed.iter().copied().max(),
            PnpmSpec::Exact(v) => installed.iter().copied().find(|i| i == v),
            PnpmSpec::Range(_, range) => installed
                .iter()
                .copied()
                .filter(|v| {
                    node_semver::Version::parse(format!("{}.{}.{}", v.major, v.minor, v.patch))
                        .is_ok_and(|s| s.satisfies(range))
                })
                .max(),
        };
        return PnpmSelection {
            wanted: spec.to_string(),
            source: PnpmSource::UserDefault,
            version,
            other_manager,
        };
    }
    PnpmSelection {
        wanted: "latest".to_owned(),
        source: PnpmSource::HighestInstalled,
        version: installed.iter().copied().max(),
        other_manager,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::toolchain::project::parse_package_manager;

    fn declared(text: &str) -> Declared<PackageManager> {
        Declared {
            value: parse_package_manager(text).unwrap(),
            source: PathBuf::from("package.json"),
        }
    }

    fn installed() -> Vec<Version> {
        vec![
            Version::new(9, 15, 9),
            Version::new(10, 4, 1),
            Version::new(10, 34, 10),
        ]
    }

    #[test]
    fn declared_pnpm_is_exact_and_never_substituted() {
        let d = declared("pnpm@10.4.1+sha512.abc");
        let s = choose(Some(&d), None, &installed());
        assert_eq!(s.version, Some(Version::new(10, 4, 1)));
        assert!(matches!(s.source, PnpmSource::Project(_)));

        let d = declared("pnpm@10.5.0");
        let s = choose(Some(&d), Some(&"10".parse().unwrap()), &installed());
        assert_eq!(s.version, None, "no debe sustituir otra version");
        assert_eq!(s.wanted, "v10.5.0");
    }

    #[test]
    fn user_default_then_highest_installed() {
        let s = choose(None, Some(&"9".parse().unwrap()), &installed());
        assert_eq!(
            (s.version, s.source),
            (Some(Version::new(9, 15, 9)), PnpmSource::UserDefault)
        );

        let s = choose(None, Some(&"12".parse().unwrap()), &installed());
        assert_eq!(s.version, None);

        let s = choose(None, None, &installed());
        assert_eq!(
            (s.version, s.source),
            (Some(Version::new(10, 34, 10)), PnpmSource::HighestInstalled)
        );

        let s = choose(None, None, &[]);
        assert_eq!(s.version, None);
    }

    #[test]
    fn other_package_manager_is_reported_and_pnpm_still_chosen() {
        let d = declared("yarn@4.5.1");
        let s = choose(Some(&d), None, &installed());
        assert_eq!(s.other_manager.as_deref(), Some("yarn@4.5.1"));
        assert_eq!(s.source, PnpmSource::HighestInstalled);
    }
}
