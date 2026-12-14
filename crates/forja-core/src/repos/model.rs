//! Resumen de un repositorio, solo con lo que Forja necesita.

use serde::Deserialize;

/// Dueño de un repo, tal como lo devuelve la API.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct Owner {
    login: String,
    #[serde(rename = "type")]
    kind: String,
}

/// Datos de un repositorio. No contiene secretos.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RepoSummary {
    /// Nombre completo, `dueño/repo`.
    pub full_name: String,
    /// Nombre corto del repo.
    pub name: String,
    #[serde(rename = "owner")]
    owner: Owner,
    /// Si el repo es privado.
    pub private: bool,
    /// Si es un fork.
    pub fork: bool,
    /// Si esta archivado.
    pub archived: bool,
    /// Rama por defecto.
    #[serde(default)]
    pub default_branch: String,
    /// URL HTTPS para clonar.
    pub clone_url: String,
    /// Descripcion, si tiene.
    #[serde(default)]
    pub description: Option<String>,
    /// Fecha del ultimo push (ISO 8601), si hay.
    #[serde(default)]
    pub pushed_at: Option<String>,
}

impl RepoSummary {
    /// Usuario u organizacion dueña del repo.
    #[must_use]
    pub fn owner_login(&self) -> &str {
        &self.owner.login
    }

    /// `true` si el dueño es una organizacion.
    #[must_use]
    pub fn owner_is_org(&self) -> bool {
        self.owner.kind.eq_ignore_ascii_case("Organization")
    }
}

#[cfg(test)]
pub(crate) mod fixtures {
    use super::RepoSummary;

    /// Construye un repo de prueba a partir de JSON como el de la API.
    pub fn repo(owner: &str, kind: &str, name: &str) -> RepoSummary {
        serde_json::from_value(serde_json::json!({
            "full_name": format!("{owner}/{name}"),
            "name": name,
            "owner": { "login": owner, "type": kind },
            "private": false,
            "fork": false,
            "archived": false,
            "default_branch": "main",
            "clone_url": format!("https://github.com/{owner}/{name}.git"),
            "description": null,
            "pushed_at": "2026-12-01T10:00:00Z",
            "campo_desconocido": 1
        }))
        .unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::repo;

    #[test]
    fn parses_api_json_ignoring_unknown_fields() {
        let r = repo("Grupo-Campestre", "Organization", "api");
        assert_eq!(r.full_name, "Grupo-Campestre/api");
        assert_eq!(r.owner_login(), "Grupo-Campestre");
        assert!(r.owner_is_org());
        assert!(r.description.is_none());
    }

    #[test]
    fn user_owner_is_not_org() {
        assert!(!repo("ana", "User", "x").owner_is_org());
    }
}
