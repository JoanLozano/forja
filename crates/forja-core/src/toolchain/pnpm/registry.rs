//! Metadatos de pnpm en el registro de npm y resolucion de versiones.

use std::collections::HashMap;
use std::str::FromStr;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use node_semver::Range;
use serde::Deserialize;

use super::{Error, Result};
use crate::toolchain::node::{Transport, Version};

/// Registro oficial de npm.
pub const DEFAULT_REGISTRY: &str = "https://registry.npmjs.org";

/// Una version publicada de pnpm.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PnpmRelease {
    /// Numero de version.
    pub version: Version,
    /// URL del `.tgz`, siempre dentro del registro.
    pub tarball: String,
    /// SHA512 publicado, en hexadecimal.
    pub sha512: String,
    /// Rango de Node que declara soportar, si lo hay.
    pub node_engine: Option<String>,
}

#[derive(Deserialize)]
struct Dist {
    tarball: String,
    #[serde(default)]
    integrity: Option<String>,
}

#[derive(Deserialize)]
struct Engines {
    #[serde(default)]
    node: Option<String>,
}

#[derive(Deserialize)]
struct RawRelease {
    version: String,
    dist: Dist,
    #[serde(default)]
    engines: Option<Engines>,
}

#[derive(Deserialize)]
struct Packument {
    versions: HashMap<String, RawRelease>,
}

/// Convierte `sha512-<base64>` en hexadecimal.
fn sri_to_hex(integrity: &str, version: &str) -> Result<String> {
    let bad = || Error::BadIntegrity(version.to_owned());
    let b64 = integrity.trim().strip_prefix("sha512-").ok_or_else(bad)?;
    let bytes = STANDARD.decode(b64).map_err(|_| bad())?;
    if bytes.len() != 64 {
        return Err(bad());
    }
    Ok(hex::encode(bytes))
}

impl PnpmRelease {
    fn from_raw(raw: RawRelease, registry: &str) -> Result<Self> {
        let version: Version = raw
            .version
            .parse()
            .map_err(|_| Error::InvalidSpec(raw.version.clone()))?;
        if !raw.dist.tarball.starts_with(&format!("{registry}/")) {
            return Err(Error::UntrustedUrl(raw.dist.tarball));
        }
        let integrity = raw
            .dist
            .integrity
            .ok_or_else(|| Error::BadIntegrity(raw.version.clone()))?;
        Ok(Self {
            version,
            tarball: raw.dist.tarball,
            sha512: sri_to_hex(&integrity, &raw.version)?,
            node_engine: raw.engines.and_then(|e| e.node),
        })
    }
}

/// Interpreta el documento de una sola version (`/pnpm/10.4.1` o `/pnpm/latest`).
///
/// # Errors
/// [`Error::BadMetadata`], [`Error::UntrustedUrl`] o [`Error::BadIntegrity`].
pub fn parse_release(json: &str, registry: &str) -> Result<PnpmRelease> {
    PnpmRelease::from_raw(serde_json::from_str(json)?, registry)
}

/// Interpreta el documento abreviado con todas las versiones. Se descartan las
/// pre-versiones y las entradas sin hash `sha512` o con URL fuera del registro.
///
/// # Errors
/// [`Error::BadMetadata`] si el JSON no tiene la forma esperada.
pub fn parse_abbreviated(json: &str, registry: &str) -> Result<Vec<PnpmRelease>> {
    let doc: Packument = serde_json::from_str(json)?;
    Ok(doc
        .versions
        .into_values()
        .filter_map(|raw| PnpmRelease::from_raw(raw, registry).ok())
        .collect())
}

/// Lo que se pide: la ultima, o una version o serie.
#[derive(Debug, Clone, PartialEq)]
pub enum PnpmSpec {
    /// La ultima version estable.
    Latest,
    /// Una version exacta.
    Exact(Version),
    /// Una serie o rango (`10`, `10.4`, `^9`).
    Range(String, Range),
}

impl FromStr for PnpmSpec {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        let t = s.trim();
        if t.eq_ignore_ascii_case("latest") {
            return Ok(Self::Latest);
        }
        if let Ok(v) = t.parse::<Version>() {
            return Ok(Self::Exact(v));
        }
        let plain = t.bytes().all(|b| {
            b.is_ascii_digit()
                || matches!(
                    b,
                    b'.' | b'x' | b'^' | b'~' | b'>' | b'<' | b'=' | b' ' | b'|' | b'-'
                )
        });
        if !plain || t.is_empty() {
            return Err(Error::InvalidSpec(s.to_owned()));
        }
        Range::parse(t)
            .map(|r| Self::Range(t.to_owned(), r))
            .map_err(|_| Error::InvalidSpec(s.to_owned()))
    }
}

impl std::fmt::Display for PnpmSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Latest => f.write_str("latest"),
            Self::Exact(v) => write!(f, "{v}"),
            Self::Range(text, _) => f.write_str(text),
        }
    }
}

/// Elige la version mas alta que cumple lo pedido.
#[must_use]
pub fn pick<'a>(spec: &PnpmSpec, releases: &'a [PnpmRelease]) -> Option<&'a PnpmRelease> {
    let ok = |r: &&PnpmRelease| match spec {
        PnpmSpec::Latest => true,
        PnpmSpec::Exact(v) => r.version == *v,
        PnpmSpec::Range(_, range) => node_semver::Version::parse(format!(
            "{}.{}.{}",
            r.version.major, r.version.minor, r.version.patch
        ))
        .is_ok_and(|v| v.satisfies(range)),
    };
    releases.iter().filter(ok).max_by_key(|r| r.version)
}

/// Cliente de metadatos del registro (la red va por un [`Transport`]).
#[derive(Debug, Clone)]
pub struct Registry {
    base: String,
}

impl Default for Registry {
    fn default() -> Self {
        Self {
            base: DEFAULT_REGISTRY.to_owned(),
        }
    }
}

impl Registry {
    /// Registro alternativo (solo para pruebas).
    #[must_use]
    pub fn with_base(base: impl Into<String>) -> Self {
        Self { base: base.into() }
    }

    /// Origen del registro, sin barra final.
    #[must_use]
    pub fn base(&self) -> &str {
        &self.base
    }

    /// Obtiene los datos de la version que cumple `spec`.
    ///
    /// Para una version exacta o `latest` pide un documento pequeño; para una
    /// serie pide el documento abreviado de todas las versiones.
    ///
    /// # Errors
    /// Errores de red, de formato, o [`Error::NoMatch`].
    pub fn fetch_release(&self, transport: &dyn Transport, spec: &PnpmSpec) -> Result<PnpmRelease> {
        match spec {
            PnpmSpec::Latest => parse_release(
                &transport.get_text(&format!("{}/pnpm/latest", self.base))?,
                &self.base,
            ),
            PnpmSpec::Exact(v) => {
                let doc = transport.get_text(&format!(
                    "{}/pnpm/{}.{}.{}",
                    self.base, v.major, v.minor, v.patch
                ))?;
                parse_release(&doc, &self.base)
            }
            PnpmSpec::Range(..) => {
                let doc = transport.get_text(&format!("{}/pnpm", self.base))?;
                let releases = parse_abbreviated(&doc, &self.base)?;
                pick(spec, &releases)
                    .cloned()
                    .ok_or_else(|| Error::NoMatch(spec.to_string()))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REG: &str = "https://registry.npmjs.org";

    /// 64 bytes en base64 = 86 caracteres + `==`.
    fn sri(byte: u8) -> String {
        format!("sha512-{}", STANDARD.encode([byte; 64]))
    }

    fn entry(version: &str, tarball: &str, integrity: Option<&str>) -> String {
        let integ = integrity.map_or(String::new(), |i| format!(r#","integrity":"{i}""#));
        format!(
            r#"{{"version":"{version}","dist":{{"tarball":"{tarball}"{integ}}},"engines":{{"node":">=18.12"}}}}"#
        )
    }

    fn tgz(v: &str) -> String {
        format!("{REG}/pnpm/-/pnpm-{v}.tgz")
    }

    #[test]
    fn parses_a_single_release_and_converts_the_hash() {
        let json = entry("10.4.1", &tgz("10.4.1"), Some(&sri(0xab)));
        let r = parse_release(&json, REG).unwrap();
        assert_eq!(r.version, Version::new(10, 4, 1));
        assert_eq!(r.sha512, "ab".repeat(64));
        assert_eq!(r.node_engine.as_deref(), Some(">=18.12"));
    }

    #[test]
    fn rejects_foreign_urls_and_bad_hashes() {
        let evil = entry("10.4.1", "https://evil.example/pnpm.tgz", Some(&sri(1)));
        assert!(matches!(
            parse_release(&evil, REG),
            Err(Error::UntrustedUrl(_))
        ));
        let near = entry(
            "10.4.1",
            "https://registry.npmjs.org.evil.io/x.tgz",
            Some(&sri(1)),
        );
        assert!(matches!(
            parse_release(&near, REG),
            Err(Error::UntrustedUrl(_))
        ));
        for bad in ["sha1-AAAA", "sha512-no base64!!", "sha512-AAAA"] {
            let json = entry("10.4.1", &tgz("10.4.1"), Some(bad));
            assert!(
                matches!(parse_release(&json, REG), Err(Error::BadIntegrity(_))),
                "{bad}"
            );
        }
        let none = entry("10.4.1", &tgz("10.4.1"), None);
        assert!(matches!(
            parse_release(&none, REG),
            Err(Error::BadIntegrity(_))
        ));
    }

    fn packument() -> String {
        let versions = [
            ("9.15.9", Some(sri(1))),
            ("10.4.1", Some(sri(2))),
            ("10.34.10", Some(sri(3))),
            ("11.0.0-alpha.1", Some(sri(4))),
            ("12.29.0", Some(sri(5))),
            ("8.0.0", None),
        ];
        let items: Vec<String> = versions
            .iter()
            .map(|(v, i)| format!(r#""{v}":{}"#, entry(v, &tgz(v), i.as_deref())))
            .collect();
        format!(r#"{{"name":"pnpm","versions":{{{}}}}}"#, items.join(","))
    }

    #[test]
    fn abbreviated_doc_drops_prereleases_and_entries_without_sha512() {
        let rs = parse_abbreviated(&packument(), REG).unwrap();
        let mut vs: Vec<_> = rs.iter().map(|r| r.version.to_string()).collect();
        vs.sort();
        assert_eq!(vs, ["v10.34.10", "v10.4.1", "v12.29.0", "v9.15.9"]);
    }

    #[test]
    fn specs_parse_and_pick_the_highest_match() {
        let rs = parse_abbreviated(&packument(), REG).unwrap();
        let pick_v = |s: &str| pick(&s.parse().unwrap(), &rs).map(|r| r.version.to_string());
        assert_eq!(pick_v("latest").as_deref(), Some("v12.29.0"));
        assert_eq!(pick_v("10").as_deref(), Some("v10.34.10"));
        assert_eq!(pick_v("10.4").as_deref(), Some("v10.4.1"));
        assert_eq!(pick_v("9.15.9").as_deref(), Some("v9.15.9"));
        assert_eq!(pick_v("^9").as_deref(), Some("v9.15.9"));
        assert_eq!(pick_v("13"), None);
        for bad in ["", "../x", "latest; rm", "10.4.1-beta"] {
            assert!(bad.parse::<PnpmSpec>().is_err(), "{bad:?}");
        }
    }

    struct Fake(Vec<(String, String)>);
    impl Transport for Fake {
        fn get_text(&self, url: &str) -> crate::toolchain::node::Result<String> {
            self.0
                .iter()
                .find(|(u, _)| u == url)
                .map(|(_, b)| b.clone())
                .ok_or_else(|| crate::toolchain::node::Error::Http(format!("404 {url}")))
        }
        fn download(
            &self,
            _: &str,
            _: &std::path::Path,
        ) -> crate::toolchain::node::Result<crate::toolchain::node::Digests> {
            unreachable!()
        }
    }

    #[test]
    fn fetch_release_uses_small_docs_for_exact_and_latest() {
        let one = entry("10.4.1", &tgz("10.4.1"), Some(&sri(2)));
        let t = Fake(vec![
            (format!("{REG}/pnpm/10.4.1"), one.clone()),
            (
                format!("{REG}/pnpm/latest"),
                entry("12.29.0", &tgz("12.29.0"), Some(&sri(5))),
            ),
            (format!("{REG}/pnpm"), packument()),
        ]);
        let reg = Registry::default();
        assert_eq!(
            reg.fetch_release(&t, &"10.4.1".parse().unwrap())
                .unwrap()
                .version,
            Version::new(10, 4, 1)
        );
        assert_eq!(
            reg.fetch_release(&t, &PnpmSpec::Latest).unwrap().version,
            Version::new(12, 29, 0)
        );
        assert_eq!(
            reg.fetch_release(&t, &"10".parse().unwrap())
                .unwrap()
                .version,
            Version::new(10, 34, 10)
        );
        assert!(matches!(
            reg.fetch_release(&t, &"13".parse().unwrap()),
            Err(Error::NoMatch(_))
        ));
    }
}
