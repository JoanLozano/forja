//! Versiones de Node y especificaciones que las seleccionan.

use std::fmt;
use std::str::FromStr;

use super::Error;

/// Version estable `major.minor.patch`. Las pre-versiones (alpha, rc) no se admiten.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    /// Numero mayor.
    pub major: u64,
    /// Numero menor.
    pub minor: u64,
    /// Parche.
    pub patch: u64,
}

fn numbers(s: &str) -> Option<Vec<u64>> {
    let s = s.strip_prefix('v').unwrap_or(s);
    s.split('.')
        .map(|p| {
            let digits = !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
            if digits { p.parse().ok() } else { None }
        })
        .collect()
}

impl Version {
    /// Crea una version.
    #[must_use]
    pub fn new(major: u64, minor: u64, patch: u64) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }
}

impl FromStr for Version {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match numbers(s).as_deref() {
            Some(&[a, b, c]) => Ok(Self::new(a, b, c)),
            _ => Err(Error::InvalidSpec(s.to_owned())),
        }
    }
}

impl fmt::Display for Version {
    /// Con la `v` de nodejs.org: `v22.11.0`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "v{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// Lo que el usuario pide: un alias o una version parcial o exacta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spec {
    /// La ultima version LTS.
    Lts,
    /// La ultima version estable.
    Latest,
    /// La ultima de una serie mayor (`22`).
    Major(u64),
    /// La ultima de una serie menor (`22.11`).
    Minor(u64, u64),
    /// Una version exacta.
    Exact(Version),
}

impl FromStr for Spec {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let bad = || Error::InvalidSpec(s.to_owned());
        match s.trim().to_ascii_lowercase().as_str() {
            "lts" => Ok(Self::Lts),
            "latest" => Ok(Self::Latest),
            other => match numbers(other).as_deref() {
                Some(&[a]) => Ok(Self::Major(a)),
                Some(&[a, b]) => Ok(Self::Minor(a, b)),
                Some(&[a, b, c]) => Ok(Self::Exact(Version::new(a, b, c))),
                _ => Err(bad()),
            },
        }
    }
}

impl fmt::Display for Spec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Lts => f.write_str("lts"),
            Self::Latest => f.write_str("latest"),
            Self::Major(a) => write!(f, "{a}"),
            Self::Minor(a, b) => write!(f, "{a}.{b}"),
            Self::Exact(v) => write!(f, "{v}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_versions_with_or_without_v() {
        assert_eq!(
            "v22.11.0".parse::<Version>().unwrap(),
            Version::new(22, 11, 0)
        );
        assert_eq!(
            "22.11.0".parse::<Version>().unwrap(),
            Version::new(22, 11, 0)
        );
        assert_eq!(Version::new(22, 11, 0).to_string(), "v22.11.0");
    }

    #[test]
    fn rejects_prereleases_and_garbage() {
        for s in [
            "v27.0.0-alpha.0.3.0",
            "22.11",
            "a.b.c",
            "1.2.3.4",
            "",
            "v",
            "1..2",
            "../1.2.3",
        ] {
            assert!(s.parse::<Version>().is_err(), "{s}");
        }
    }

    #[test]
    fn parses_specs() {
        assert_eq!("LTS".parse::<Spec>().unwrap(), Spec::Lts);
        assert_eq!("latest".parse::<Spec>().unwrap(), Spec::Latest);
        assert_eq!("22".parse::<Spec>().unwrap(), Spec::Major(22));
        assert_eq!("v22.11".parse::<Spec>().unwrap(), Spec::Minor(22, 11));
        assert_eq!(
            "22.11.0".parse::<Spec>().unwrap(),
            Spec::Exact(Version::new(22, 11, 0))
        );
        assert!("lts/jod".parse::<Spec>().is_err());
        assert!("22.x".parse::<Spec>().is_err());
    }

    #[test]
    fn versions_order_numerically() {
        assert!(Version::new(22, 9, 0) < Version::new(22, 10, 0));
        assert!(Version::new(9, 0, 0) < Version::new(10, 0, 0));
    }
}
