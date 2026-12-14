//! Modelo de cuenta: datos publicos, sin secretos.

use std::fmt;
use std::str::FromStr;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::Error;

/// Host de GitHub por defecto.
pub const DEFAULT_HOST: &str = "github.com";

/// Perfil de una cuenta: decide donde se clonan los repos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Profile {
    /// Cuenta de trabajo (`~/work/<org>/<repo>`).
    Work,
    /// Cuenta personal (`~/personal/<repo>`).
    Personal,
}

impl fmt::Display for Profile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Work => "work",
            Self::Personal => "personal",
        })
    }
}

impl FromStr for Profile {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "work" => Ok(Self::Work),
            "personal" => Ok(Self::Personal),
            _ => Err(Error::UnknownProfile(s.to_owned())),
        }
    }
}

/// Una cuenta de GitHub. No contiene el token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    /// Nombre de usuario en GitHub.
    pub login: String,
    /// Id numerico de GitHub (estable aunque cambie el usuario).
    pub id: u64,
    /// Perfil de la cuenta.
    pub profile: Profile,
    /// Host de GitHub.
    pub host: String,
    /// Fecha de alta, en segundos Unix.
    pub added_at: u64,
}

impl Account {
    /// Crea una cuenta de `github.com` con la fecha actual.
    #[must_use]
    pub fn new(login: impl Into<String>, id: u64, profile: Profile) -> Self {
        let added_at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        Self {
            login: login.into(),
            id,
            profile,
            host: DEFAULT_HOST.to_owned(),
            added_at,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_round_trips_through_text() {
        for p in [Profile::Work, Profile::Personal] {
            assert_eq!(p.to_string().parse::<Profile>().unwrap(), p);
        }
        assert!("WORK".parse::<Profile>().is_ok());
        assert!("otro".parse::<Profile>().is_err());
    }
}
