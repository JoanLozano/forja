//! Errores del listado de repos.

/// Resultado del modulo de repos.
pub type Result<T> = std::result::Result<T, Error>;

/// Errores posibles al listar repos.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// El token es invalido, fue revocado o expiro.
    #[error("GitHub rechazo el token (invalido o revocado); vuelve a agregar la cuenta")]
    Unauthorized,
    /// Se alcanzo el limite de uso de la API.
    #[error("limite de uso de la API de GitHub alcanzado{}", reset_hint(*.reset_at))]
    RateLimited {
        /// Momento en que se restablece, en segundos Unix, si GitHub lo indica.
        reset_at: Option<u64>,
    },
    /// Otro fallo al hablar con la API de GitHub.
    #[error("error de GitHub: {0}")]
    Github(Box<octocrab::Error>),
}

fn reset_hint(reset_at: Option<u64>) -> String {
    reset_at.map_or_else(String::new, |t| {
        format!(" (se restablece en el segundo Unix {t})")
    })
}

impl From<octocrab::Error> for Error {
    fn from(e: octocrab::Error) -> Self {
        if let octocrab::Error::GitHub { source, .. } = &e {
            let status = source.status_code.as_u16();
            if status == 401 {
                return Self::Unauthorized;
            }
            let limited = status == 429
                || (status == 403 && source.message.to_ascii_lowercase().contains("rate limit"));
            if limited {
                return Self::RateLimited {
                    reset_at: source.rate_limit_reset,
                };
            }
        }
        Self::Github(Box::new(e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_limit_message_includes_reset_when_known() {
        let with = Error::RateLimited { reset_at: Some(10) }.to_string();
        let without = Error::RateLimited { reset_at: None }.to_string();
        assert!(with.contains("10"));
        assert!(!without.contains("segundo Unix"));
    }
}
