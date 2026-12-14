//! Indice de versiones de nodejs.org (`index.json`) y resolucion de especificaciones.

use serde::Deserialize;

use super::{Error, Result, Spec, Version};

/// Una version publicada de Node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    /// Numero de version.
    pub version: Version,
    /// Nombre en clave de la serie LTS, en minusculas (`jod`), si es LTS.
    pub lts: Option<String>,
}

impl Release {
    /// `true` si pertenece a una serie LTS.
    #[must_use]
    pub fn is_lts(&self) -> bool {
        self.lts.is_some()
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum LtsField {
    Name(String),
    Flag(bool),
}

#[derive(Deserialize)]
struct Entry {
    version: String,
    lts: LtsField,
}

/// Interpreta `index.json`. Se descartan las pre-versiones (alpha, rc, nightly).
///
/// # Errors
/// [`Error::BadIndex`] si el texto no es un JSON con la forma esperada.
pub fn parse_index(json: &str) -> Result<Vec<Release>> {
    let entries: Vec<Entry> = serde_json::from_str(json)?;
    Ok(entries
        .into_iter()
        .filter_map(|e| {
            let version = e.version.parse().ok()?;
            let lts = match e.lts {
                LtsField::Name(n) => Some(n.to_ascii_lowercase()),
                LtsField::Flag(true) => Some(String::new()),
                LtsField::Flag(false) => None,
            };
            Some(Release { version, lts })
        })
        .collect())
}

/// Elige la version mas alta que cumple la especificacion.
///
/// # Errors
/// [`Error::NoMatch`] si ninguna version publicada la cumple.
pub fn resolve(spec: Spec, releases: &[Release]) -> Result<Version> {
    let matches = |r: &&Release| match spec {
        Spec::Lts => r.is_lts(),
        Spec::Latest => true,
        Spec::Major(a) => r.version.major == a,
        Spec::Minor(a, b) => r.version.major == a && r.version.minor == b,
        Spec::Exact(v) => r.version == v,
    };
    releases
        .iter()
        .filter(matches)
        .map(|r| r.version)
        .max()
        .ok_or_else(|| Error::NoMatch(spec.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const INDEX: &str = r#"[
      {"version":"v27.0.0-alpha.0.3.0","lts":false},
      {"version":"v26.1.0","lts":false},
      {"version":"v24.2.0","lts":"Krypton"},
      {"version":"v24.10.1","lts":"Krypton"},
      {"version":"v22.24.0","lts":"Jod"},
      {"version":"v22.9.0","lts":"Jod"},
      {"version":"v21.7.3","lts":false}
    ]"#;

    fn releases() -> Vec<Release> {
        parse_index(INDEX).unwrap()
    }

    #[test]
    fn prereleases_are_dropped() {
        assert_eq!(releases().len(), 6);
    }

    #[test]
    fn resolves_aliases_and_partial_specs() {
        let r = releases();
        assert_eq!(resolve(Spec::Lts, &r).unwrap(), Version::new(24, 10, 1));
        assert_eq!(resolve(Spec::Latest, &r).unwrap(), Version::new(26, 1, 0));
        assert_eq!(
            resolve(Spec::Major(22), &r).unwrap(),
            Version::new(22, 24, 0)
        );
        assert_eq!(
            resolve(Spec::Minor(24, 2), &r).unwrap(),
            Version::new(24, 2, 0)
        );
        assert_eq!(
            resolve(Spec::Exact(Version::new(21, 7, 3)), &r).unwrap(),
            Version::new(21, 7, 3)
        );
    }

    #[test]
    fn unknown_versions_do_not_match() {
        let r = releases();
        assert!(matches!(
            resolve(Spec::Major(99), &r),
            Err(Error::NoMatch(_))
        ));
        assert!(matches!(
            resolve(Spec::Exact(Version::new(22, 0, 0)), &r),
            Err(Error::NoMatch(_))
        ));
    }

    #[test]
    fn bad_json_is_an_error() {
        assert!(matches!(parse_index("{}"), Err(Error::BadIndex(_))));
    }
}
