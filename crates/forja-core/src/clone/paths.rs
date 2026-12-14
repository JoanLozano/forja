//! Rutas de destino. Los nombres vienen de la API y no son de fiar: se validan
//! para que ningun repo pueda escribir fuera de su carpeta base.

use std::path::PathBuf;

use directories::UserDirs;

use super::{Error, Result};
use crate::accounts::Profile;

/// Carpetas base de cada perfil.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Roots {
    /// Base de las cuentas de trabajo (`~/work`).
    pub work: PathBuf,
    /// Base de las cuentas personales (`~/personal`).
    pub personal: PathBuf,
}

impl Roots {
    /// `~/work` y `~/personal`.
    ///
    /// # Errors
    /// [`Error::NoHomeDir`] si el sistema no indica la carpeta personal.
    pub fn from_home() -> Result<Self> {
        let home = UserDirs::new().ok_or(Error::NoHomeDir)?;
        Ok(Self::under(home.home_dir()))
    }

    /// `work` y `personal` dentro de una carpeta dada (util en tests).
    #[must_use]
    pub fn under(base: &std::path::Path) -> Self {
        Self {
            work: base.join("work"),
            personal: base.join("personal"),
        }
    }
}

/// Nombres que Windows reserva como dispositivos, con o sin extension.
const RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

fn validate(name: &str) -> Result<()> {
    let stem = name.split('.').next().unwrap_or("");
    let ok = !name.is_empty()
        && name.len() <= 100
        && name != "."
        && name != ".."
        && !name.ends_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        && !RESERVED.iter().any(|r| r.eq_ignore_ascii_case(stem));
    if ok {
        Ok(())
    } else {
        Err(Error::InvalidName(name.to_owned()))
    }
}

/// Carpeta donde se clona un repo segun el perfil de la cuenta:
/// `work/<dueño>/<repo>` o `personal/<repo>`.
///
/// # Errors
/// [`Error::InvalidName`] si el dueño o el repo no son seguros como carpeta.
pub fn destination(roots: &Roots, profile: Profile, owner: &str, repo: &str) -> Result<PathBuf> {
    validate(owner)?;
    validate(repo)?;
    Ok(match profile {
        Profile::Work => roots.work.join(owner).join(repo),
        Profile::Personal => roots.personal.join(repo),
    })
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn roots() -> Roots {
        Roots::under(Path::new("base"))
    }

    #[test]
    fn work_uses_owner_and_repo_personal_only_repo() {
        let w = destination(&roots(), Profile::Work, "Grupo-Campestre", "api").unwrap();
        let p = destination(&roots(), Profile::Personal, "JoanLozano", "forja").unwrap();
        assert_eq!(
            w,
            Path::new("base")
                .join("work")
                .join("Grupo-Campestre")
                .join("api")
        );
        assert_eq!(p, Path::new("base").join("personal").join("forja"));
    }

    #[test]
    fn accepts_normal_github_names() {
        for n in ["forja", "Joan-Lozano", "my_repo.js", ".github", "a1"] {
            assert!(validate(n).is_ok(), "{n}");
        }
    }

    #[test]
    fn rejects_traversal_separators_and_reserved_names() {
        for n in [
            "",
            ".",
            "..",
            "../x",
            "a/b",
            "a\\b",
            "C:",
            "x y",
            "con",
            "NUL.txt",
            "com1",
            "lpt9.log",
            "trailing.",
            "a:b",
            "ñandú",
        ] {
            assert!(
                matches!(validate(n), Err(Error::InvalidName(_))),
                "debia rechazar {n:?}"
            );
        }
        assert!(validate(&"a".repeat(101)).is_err());
    }

    #[test]
    fn invalid_owner_or_repo_never_builds_a_path() {
        assert!(destination(&roots(), Profile::Work, "..", "x").is_err());
        assert!(destination(&roots(), Profile::Personal, "ok", "../../etc").is_err());
    }
}
