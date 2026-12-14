//! Almacen de tokens: el llavero del sistema en produccion, memoria en tests.

use std::collections::HashMap;
use std::sync::Mutex;

use secrecy::{ExposeSecret, SecretString};

use super::Result;

/// Nombre del servicio bajo el que se guardan los tokens en el llavero.
const SERVICE: &str = "forja";

/// Donde se guardan los tokens de acceso. Nunca se escriben a disco en claro.
pub trait TokenStore {
    /// Guarda (o reemplaza) el token de una cuenta.
    ///
    /// # Errors
    /// Falla si el almacen no esta disponible.
    fn set(&self, login: &str, token: &SecretString) -> Result<()>;

    /// Lee el token de una cuenta; `None` si no hay.
    ///
    /// # Errors
    /// Falla si el almacen no esta disponible.
    fn get(&self, login: &str) -> Result<Option<SecretString>>;

    /// Borra el token de una cuenta. No falla si no existia.
    ///
    /// # Errors
    /// Falla si el almacen no esta disponible.
    fn delete(&self, login: &str) -> Result<()>;
}

/// Llavero del sistema: Credential Manager, Keychain o Secret Service.
#[derive(Debug, Default, Clone, Copy)]
pub struct KeyringStore;

impl KeyringStore {
    fn entry(login: &str) -> Result<keyring::Entry> {
        Ok(keyring::Entry::new(SERVICE, &format!("github:{login}"))?)
    }
}

impl TokenStore for KeyringStore {
    fn set(&self, login: &str, token: &SecretString) -> Result<()> {
        Ok(Self::entry(login)?.set_password(token.expose_secret())?)
    }

    fn get(&self, login: &str) -> Result<Option<SecretString>> {
        match Self::entry(login)?.get_password() {
            Ok(t) => Ok(Some(SecretString::from(t))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn delete(&self, login: &str) -> Result<()> {
        match Self::entry(login)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e.into()),
        }
    }
}

/// Almacen en memoria, para tests.
#[derive(Debug, Default)]
pub struct MemoryStore {
    tokens: Mutex<HashMap<String, SecretString>>,
}

impl MemoryStore {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, SecretString>> {
        self.tokens
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl TokenStore for MemoryStore {
    fn set(&self, login: &str, token: &SecretString) -> Result<()> {
        self.lock()
            .insert(login.to_ascii_lowercase(), token.clone());
        Ok(())
    }

    fn get(&self, login: &str) -> Result<Option<SecretString>> {
        Ok(self.lock().get(&login.to_ascii_lowercase()).cloned())
    }

    fn delete(&self, login: &str) -> Result<()> {
        self.lock().remove(&login.to_ascii_lowercase());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token(s: &str) -> SecretString {
        SecretString::from(s.to_owned())
    }

    #[test]
    fn memory_store_set_get_delete() {
        let s = MemoryStore::default();
        assert!(s.get("ana").unwrap().is_none());
        s.set("ana", &token("t1")).unwrap();
        s.set("Beta", &token("t2")).unwrap();
        assert_eq!(s.get("ANA").unwrap().unwrap().expose_secret(), "t1");
        assert_eq!(s.get("beta").unwrap().unwrap().expose_secret(), "t2");
        s.delete("ana").unwrap();
        s.delete("ana").unwrap();
        assert!(s.get("ana").unwrap().is_none());
    }

    #[test]
    fn debug_output_never_shows_the_token() {
        let s = MemoryStore::default();
        s.set("ana", &token("super-secreto")).unwrap();
        assert!(!format!("{s:?}").contains("super-secreto"));
    }

    /// Prueba real contra el llavero del sistema. Se ignora por defecto porque
    /// en CI sin sesion grafica puede no haber llavero.
    #[test]
    #[ignore = "requiere llavero del sistema"]
    fn keyring_round_trip() {
        let s = KeyringStore;
        let login = "forja-test-roundtrip";
        s.set(login, &token("valor")).unwrap();
        assert_eq!(s.get(login).unwrap().unwrap().expose_secret(), "valor");
        s.delete(login).unwrap();
        assert!(s.get(login).unwrap().is_none());
    }
}
