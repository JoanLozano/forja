//! Registro de cuentas persistido en un archivo TOML de usuario.

use std::fs;
use std::path::{Path, PathBuf};

use directories::ProjectDirs;
use serde::{Deserialize, Serialize};

use super::{Account, Error, Result};

/// Lista de cuentas y cuenta activa.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Registry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    active: Option<String>,
    #[serde(default, rename = "account")]
    accounts: Vec<Account>,
}

impl Registry {
    /// Ruta por defecto: `accounts.toml` en el directorio de configuracion del usuario.
    ///
    /// # Errors
    /// Falla si el sistema no tiene un directorio de configuracion de usuario.
    pub fn default_path() -> Result<PathBuf> {
        ProjectDirs::from("", "", "forja")
            .map(|d| d.config_dir().join("accounts.toml"))
            .ok_or(Error::NoConfigDir)
    }

    /// Carga el registro; si el archivo no existe devuelve uno vacio.
    ///
    /// # Errors
    /// Falla si el archivo no se puede leer o no es TOML valido.
    pub fn load(path: &Path) -> Result<Self> {
        match fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text).map_err(|source| Error::Parse {
                path: path.to_owned(),
                source,
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(source) => Err(Error::Io {
                path: path.to_owned(),
                source,
            }),
        }
    }

    /// Guarda el registro, creando el directorio si hace falta.
    ///
    /// # Errors
    /// Falla si no se puede serializar o escribir.
    pub fn save(&self, path: &Path) -> Result<()> {
        let io = |source| Error::Io {
            path: path.to_owned(),
            source,
        };
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(io)?;
        }
        fs::write(path, toml::to_string_pretty(self)?).map_err(io)
    }

    /// Cuentas registradas, en orden de alta.
    #[must_use]
    pub fn list(&self) -> &[Account] {
        &self.accounts
    }

    /// Busca una cuenta por usuario (sin distinguir mayusculas, como GitHub).
    #[must_use]
    pub fn get(&self, login: &str) -> Option<&Account> {
        self.accounts
            .iter()
            .find(|a| a.login.eq_ignore_ascii_case(login))
    }

    /// Cuenta activa, si hay una.
    #[must_use]
    pub fn active(&self) -> Option<&Account> {
        self.active.as_deref().and_then(|l| self.get(l))
    }

    /// Agrega una cuenta. La primera que se agrega queda activa.
    ///
    /// # Errors
    /// [`Error::Duplicate`] si ya existe una cuenta con ese usuario.
    pub fn add(&mut self, account: Account) -> Result<()> {
        if self.get(&account.login).is_some() {
            return Err(Error::Duplicate(account.login));
        }
        if self.active.is_none() {
            self.active = Some(account.login.clone());
        }
        self.accounts.push(account);
        Ok(())
    }

    /// Quita una cuenta. Si era la activa, pasa a serlo la primera restante.
    ///
    /// # Errors
    /// [`Error::NotFound`] si no existe.
    pub fn remove(&mut self, login: &str) -> Result<Account> {
        let idx = self
            .accounts
            .iter()
            .position(|a| a.login.eq_ignore_ascii_case(login))
            .ok_or_else(|| Error::NotFound(login.to_owned()))?;
        let removed = self.accounts.remove(idx);
        if self.active().is_none() {
            self.active = self.accounts.first().map(|a| a.login.clone());
        }
        Ok(removed)
    }

    /// Marca una cuenta como activa.
    ///
    /// # Errors
    /// [`Error::NotFound`] si no existe.
    pub fn set_active(&mut self, login: &str) -> Result<()> {
        let found = self
            .get(login)
            .map(|a| a.login.clone())
            .ok_or_else(|| Error::NotFound(login.to_owned()))?;
        self.active = Some(found);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::Profile;

    fn three() -> Registry {
        let mut r = Registry::default();
        r.add(Account::new("ana", 1, Profile::Personal)).unwrap();
        r.add(Account::new("acme-dev", 2, Profile::Work)).unwrap();
        r.add(Account::new("beta-dev", 3, Profile::Work)).unwrap();
        r
    }

    #[test]
    fn supports_three_accounts_and_first_is_active() {
        let r = three();
        assert_eq!(r.list().len(), 3);
        assert_eq!(r.active().unwrap().login, "ana");
    }

    #[test]
    fn rejects_duplicates_ignoring_case() {
        let mut r = three();
        let err = r.add(Account::new("ANA", 9, Profile::Work)).unwrap_err();
        assert!(matches!(err, Error::Duplicate(_)));
    }

    #[test]
    fn set_active_and_remove_active_falls_back() {
        let mut r = three();
        r.set_active("beta-dev").unwrap();
        assert_eq!(r.active().unwrap().login, "beta-dev");
        r.remove("beta-dev").unwrap();
        assert_eq!(r.active().unwrap().login, "ana");
        assert!(matches!(r.remove("nadie"), Err(Error::NotFound(_))));
        assert!(matches!(r.set_active("nadie"), Err(Error::NotFound(_))));
    }

    #[test]
    fn save_and_load_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub").join("accounts.toml");
        assert_eq!(Registry::load(&path).unwrap(), Registry::default());
        let r = three();
        r.save(&path).unwrap();
        assert_eq!(Registry::load(&path).unwrap(), r);
    }
}
