//! Eleccion de la version de Node para un proyecto.

use std::path::PathBuf;

use super::node::{Release, Version};
use super::project::{Declared, NodeRequest};

/// Elige la version mas alta entre `candidates` que cumple `request`.
#[must_use]
pub fn pick(request: &NodeRequest, candidates: &[Release]) -> Option<Version> {
    let matches = |r: &&Release| match request {
        NodeRequest::Lts => r.is_lts(),
        NodeRequest::LtsNamed(name) => r.lts.as_deref() == Some(name.as_str()),
        NodeRequest::Latest => true,
        NodeRequest::Range(_, range) => {
            let text = format!(
                "{}.{}.{}",
                r.version.major, r.version.minor, r.version.patch
            );
            node_semver::Version::parse(&text).is_ok_and(|v| v.satisfies(range))
        }
    };
    candidates.iter().filter(matches).map(|r| r.version).max()
}

/// De donde salio la version elegida.
#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    /// La declara el repo en este archivo.
    Project(PathBuf),
    /// Una fijacion personal para este proyecto (en la configuracion de usuario).
    Pin,
    /// La version por defecto personal.
    UserDefault,
    /// No hay nada declarado: se usa la LTS.
    DefaultLts,
}

/// Resultado de la eleccion.
#[derive(Debug, Clone, PartialEq)]
pub struct Selection {
    /// Lo que se pidio.
    pub request: NodeRequest,
    /// De donde salio.
    pub source: Source,
    /// La version instalada que lo cumple; `None` si hay que instalarla.
    pub version: Option<Version>,
}

/// Aplica la precedencia: lo que declara el repo, luego la fijacion personal del
/// proyecto, luego el valor por defecto personal y por ultimo la LTS.
///
/// `installed` son las versiones ya instaladas: esta funcion nunca usa la red.
#[must_use]
pub fn choose(
    declared: Option<&Declared<NodeRequest>>,
    pin: Option<&NodeRequest>,
    user_default: Option<&NodeRequest>,
    installed: &[Release],
) -> Selection {
    let (request, source) = if let Some(d) = declared {
        (d.value.clone(), Source::Project(d.source.clone()))
    } else if let Some(p) = pin {
        (p.clone(), Source::Pin)
    } else if let Some(u) = user_default {
        (u.clone(), Source::UserDefault)
    } else {
        (NodeRequest::Lts, Source::DefaultLts)
    };
    let version = pick(&request, installed);
    Selection {
        request,
        source,
        version,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::toolchain::project::{parse_range, parse_version_file};

    fn rel(v: &str, lts: Option<&str>) -> Release {
        Release {
            version: v.parse().unwrap(),
            lts: lts.map(str::to_owned),
        }
    }

    fn installed() -> Vec<Release> {
        vec![
            rel("v20.18.0", Some("iron")),
            rel("v22.11.0", Some("jod")),
            rel("v22.2.0", Some("jod")),
            rel("v23.1.0", None),
        ]
    }

    fn req(s: &str) -> NodeRequest {
        parse_version_file(s).unwrap()
    }

    #[test]
    fn pick_handles_each_kind_of_request() {
        let i = installed();
        assert_eq!(pick(&NodeRequest::Lts, &i), Some(Version::new(22, 11, 0)));
        assert_eq!(pick(&req("lts/iron"), &i), Some(Version::new(20, 18, 0)));
        assert_eq!(pick(&req("lts/hydrogen"), &i), None);
        assert_eq!(pick(&NodeRequest::Latest, &i), Some(Version::new(23, 1, 0)));
        assert_eq!(pick(&req("22"), &i), Some(Version::new(22, 11, 0)));
        assert_eq!(pick(&req("22.2"), &i), Some(Version::new(22, 2, 0)));
        assert_eq!(pick(&req("24"), &i), None);
    }

    #[test]
    fn pick_handles_npm_ranges_and_or() {
        let i = installed();
        assert_eq!(
            pick(&parse_range(">=18 <22").unwrap(), &i),
            Some(Version::new(20, 18, 0))
        );
        assert_eq!(
            pick(&parse_range("^20 || ^22").unwrap(), &i),
            Some(Version::new(22, 11, 0))
        );
        assert_eq!(pick(&parse_range("^18").unwrap(), &i), None);
    }

    #[test]
    fn precedence_is_project_then_pin_then_default_then_lts() {
        let i = installed();
        let declared = Declared {
            value: req("20"),
            source: PathBuf::from(".nvmrc"),
        };
        let pin = req("23");
        let default = req("lts/jod");

        let s = choose(Some(&declared), Some(&pin), Some(&default), &i);
        assert_eq!(s.version, Some(Version::new(20, 18, 0)));
        assert_eq!(s.source, Source::Project(PathBuf::from(".nvmrc")));

        let s = choose(None, Some(&pin), Some(&default), &i);
        assert_eq!(
            (s.version, s.source),
            (Some(Version::new(23, 1, 0)), Source::Pin)
        );

        let s = choose(None, None, Some(&default), &i);
        assert_eq!(s.source, Source::UserDefault);

        let s = choose(None, None, None, &i);
        assert_eq!(
            (s.version, s.source),
            (Some(Version::new(22, 11, 0)), Source::DefaultLts)
        );
    }

    #[test]
    fn missing_version_is_reported_not_substituted() {
        let declared = Declared {
            value: req("18"),
            source: PathBuf::from("package.json"),
        };
        let s = choose(Some(&declared), None, None, &installed());
        assert_eq!(s.version, None);
        assert_eq!(s.request.to_string(), "18");
    }

    #[test]
    fn requests_round_trip_through_text() {
        assert_eq!(
            "lts/jod".parse::<NodeRequest>().unwrap().to_string(),
            "lts/jod"
        );
        assert_eq!("lts".parse::<NodeRequest>().unwrap(), NodeRequest::Lts);
        assert!("???".parse::<NodeRequest>().is_err());
    }
}
