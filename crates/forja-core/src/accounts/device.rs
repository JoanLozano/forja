//! OAuth device flow de GitHub (sin secreto de cliente ni callback).

use std::time::Duration;

use http::header::ACCEPT;
use octocrab::Octocrab;
use octocrab::auth::DeviceCodes;
use secrecy::SecretString;

use super::{Error, Result};

/// Client ID de la OAuth App de Forja. Es publico por diseno: el device flow
/// no usa secreto de cliente.
pub const CLIENT_ID: &str = "Ov23liibWTldfuY1AVzc";

/// Permisos que se piden: clonar, leer organizaciones y usar workflows.
pub const SCOPES: [&str; 3] = ["repo", "read:org", "workflow"];

/// Identidad de la cuenta autorizada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    /// Nombre de usuario.
    pub login: String,
    /// Id numerico de GitHub.
    pub id: u64,
}

/// Flujo en curso: se muestra el codigo al usuario y luego se espera la autorizacion.
pub struct DeviceFlow {
    crab: Octocrab,
    client_id: SecretString,
    codes: DeviceCodes,
}

impl DeviceFlow {
    /// Pide a GitHub un codigo de dispositivo.
    ///
    /// # Errors
    /// Falla si no hay red o GitHub rechaza la peticion (por ejemplo, si el
    /// device flow no esta activado en la OAuth App).
    pub async fn start(client_id: &str, scopes: &[&str]) -> Result<Self> {
        let crab = Octocrab::builder()
            .base_uri("https://github.com")
            .and_then(|b| b.add_header(ACCEPT, "application/json".to_owned()).build())
            .map_err(Box::new)?;
        let client_id = SecretString::from(client_id.to_owned());
        let codes = crab
            .authenticate_as_device(&client_id, scopes)
            .await
            .map_err(Box::new)?;
        Ok(Self {
            crab,
            client_id,
            codes,
        })
    }

    /// Codigo que el usuario debe escribir en la pagina de verificacion.
    #[must_use]
    pub fn user_code(&self) -> &str {
        &self.codes.user_code
    }

    /// Pagina donde se escribe el codigo.
    #[must_use]
    pub fn verification_uri(&self) -> &str {
        &self.codes.verification_uri
    }

    /// Espera a que el usuario autorice y devuelve el token y la identidad.
    ///
    /// # Errors
    /// [`Error::DeviceCodeExpired`] si pasa el plazo de GitHub sin autorizacion;
    /// otros errores si falla la red o la API.
    pub async fn finish(self) -> Result<(SecretString, Identity)> {
        let deadline = Duration::from_secs(self.codes.expires_in);
        let oauth = tokio::time::timeout(
            deadline,
            self.codes.poll_until_available(&self.crab, &self.client_id),
        )
        .await
        .map_err(|_| Error::DeviceCodeExpired)?
        .map_err(Box::new)?;

        let api = Octocrab::builder()
            .personal_token(oauth.access_token.clone())
            .build()
            .map_err(Box::new)?;
        let user = api.current().user().await.map_err(Box::new)?;
        Ok((
            oauth.access_token,
            Identity {
                login: user.login,
                id: user.id.0,
            },
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_id_and_scopes_are_set() {
        assert!(CLIENT_ID.starts_with("Ov23"));
        assert_eq!(SCOPES, ["repo", "read:org", "workflow"]);
    }
}
