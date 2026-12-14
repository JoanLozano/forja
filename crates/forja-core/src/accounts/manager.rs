//! Operaciones de alto nivel: registro en disco + tokens en el llavero.

use std::path::PathBuf;

use secrecy::SecretString;

use super::{Account, Error, Registry, Result, TokenStore};

/// Gestor de cuentas: mantiene coherentes el registro y el almacen de tokens.
pub struct Accounts<S: TokenStore> {
    path: PathBuf,
    registry: Registry,
    store: S,
}

impl<S: TokenStore> Accounts<S> {
    /// Abre el gestor leyendo el registro de `path`.
    ///
    /// # Errors
    /// Falla si el registro existe pero no se puede leer.
    pub fn open(path: PathBuf, store: S) -> Result<Self> {
        let registry = Registry::load(&path)?;
        Ok(Self {
            path,
            registry,
            store,
        })
    }

    /// Cuentas registradas.
    #[must_use]
    pub fn list(&self) -> &[Account] {
        self.registry.list()
    }

    /// Cuenta activa.
    #[must_use]
    pub fn active(&self) -> Option<&Account> {
        self.registry.active()
    }

    /// Agrega una cuenta con su token. Si falla al persistir, no deja nada a medias.
    ///
    /// # Errors
    /// [`Error::Duplicate`] si ya existe; errores de llavero o de disco.
    pub fn add(&mut self, account: &Account, token: &SecretString) -> Result<()> {
        let mut next = self.registry.clone();
        next.add(account.clone())?;
        self.store.set(&account.login, token)?;
        if let Err(e) = next.save(&self.path) {
            let _ = self.store.delete(&account.login);
            return Err(e);
        }
        self.registry = next;
        Ok(())
    }

    /// Quita una cuenta y borra su token del llavero.
    ///
    /// # Errors
    /// [`Error::NotFound`] si no existe; errores de llavero o de disco.
    pub fn remove(&mut self, login: &str) -> Result<()> {
        let mut next = self.registry.clone();
        let removed = next.remove(login)?;
        next.save(&self.path)?;
        self.store.delete(&removed.login)?;
        self.registry = next;
        Ok(())
    }

    /// Cambia la cuenta activa.
    ///
    /// # Errors
    /// [`Error::NotFound`] si no existe; errores de disco.
    pub fn set_active(&mut self, login: &str) -> Result<()> {
        let mut next = self.registry.clone();
        next.set_active(login)?;
        next.save(&self.path)?;
        self.registry = next;
        Ok(())
    }

    /// Token de una cuenta registrada.
    ///
    /// # Errors
    /// [`Error::NotFound`] si la cuenta no existe o no tiene token guardado.
    pub fn token(&self, login: &str) -> Result<SecretString> {
        let account = self
            .registry
            .get(login)
            .ok_or_else(|| Error::NotFound(login.to_owned()))?;
        self.store
            .get(&account.login)?
            .ok_or_else(|| Error::NotFound(login.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use secrecy::ExposeSecret;

    use super::*;
    use crate::accounts::{MemoryStore, Profile};

    fn token(s: &str) -> SecretString {
        SecretString::from(s.to_owned())
    }

    #[test]
    fn three_accounts_with_separate_tokens_persist() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("accounts.toml");
        let mut a = Accounts::open(path.clone(), MemoryStore::default()).unwrap();
        a.add(&Account::new("ana", 1, Profile::Personal), &token("t-ana"))
            .unwrap();
        a.add(&Account::new("acme", 2, Profile::Work), &token("t-acme"))
            .unwrap();
        a.add(&Account::new("beta", 3, Profile::Work), &token("t-beta"))
            .unwrap();

        assert_eq!(a.list().len(), 3);
        assert_eq!(a.token("acme").unwrap().expose_secret(), "t-acme");
        assert_eq!(a.token("BETA").unwrap().expose_secret(), "t-beta");

        let reopened = Accounts::open(path, MemoryStore::default()).unwrap();
        assert_eq!(reopened.list().len(), 3);
        assert_eq!(reopened.active().unwrap().login, "ana");
    }

    #[test]
    fn registry_file_never_contains_tokens() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("accounts.toml");
        let mut a = Accounts::open(path.clone(), MemoryStore::default()).unwrap();
        a.add(
            &Account::new("ana", 1, Profile::Work),
            &token("gho_secreto"),
        )
        .unwrap();
        let text = std::fs::read_to_string(path).unwrap();
        assert!(!text.contains("gho_secreto"));
    }

    #[test]
    fn remove_deletes_token_and_duplicates_leave_no_residue() {
        let dir = tempfile::tempdir().unwrap();
        let mut a =
            Accounts::open(dir.path().join("accounts.toml"), MemoryStore::default()).unwrap();
        a.add(&Account::new("ana", 1, Profile::Work), &token("t1"))
            .unwrap();
        let dup = a.add(&Account::new("ana", 1, Profile::Work), &token("otro"));
        assert!(matches!(dup, Err(Error::Duplicate(_))));
        assert_eq!(a.token("ana").unwrap().expose_secret(), "t1");

        a.remove("ana").unwrap();
        assert_eq!(a.list().len(), 0);
        assert!(matches!(a.token("ana"), Err(Error::NotFound(_))));
    }

    #[test]
    fn set_active_switches_account() {
        let dir = tempfile::tempdir().unwrap();
        let mut a =
            Accounts::open(dir.path().join("accounts.toml"), MemoryStore::default()).unwrap();
        a.add(&Account::new("ana", 1, Profile::Work), &token("t1"))
            .unwrap();
        a.add(&Account::new("beta", 2, Profile::Work), &token("t2"))
            .unwrap();
        a.set_active("beta").unwrap();
        assert_eq!(a.active().unwrap().login, "beta");
    }
}
