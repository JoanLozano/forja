//! Plataforma, nombre del archivo oficial y checksums publicados.

use super::{Error, Result, Version};

/// Formato del archivo comprimido.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Archive {
    /// `.zip` (Windows).
    Zip,
    /// `.tar.gz` (macOS y Linux).
    TarGz,
}

/// Sistema operativo y arquitectura, con los nombres que usa nodejs.org.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Platform {
    os: &'static str,
    arch: &'static str,
}

impl Platform {
    /// Plataforma en la que corre Forja.
    ///
    /// # Errors
    /// [`Error::UnsupportedPlatform`] si no hay binarios oficiales para ella.
    pub fn current() -> Result<Self> {
        Self::from_parts(std::env::consts::OS, std::env::consts::ARCH)
    }

    /// Traduce los nombres de Rust (`windows`, `x86_64`...) a los de nodejs.org.
    ///
    /// # Errors
    /// [`Error::UnsupportedPlatform`] si la combinacion no tiene binarios oficiales.
    pub fn from_parts(os: &str, arch: &str) -> Result<Self> {
        let node_os = match os {
            "windows" => "win",
            "macos" => "darwin",
            "linux" => "linux",
            _ => return Err(unsupported(os, arch)),
        };
        let node_arch = match arch {
            "x86_64" => "x64",
            "aarch64" => "arm64",
            _ => return Err(unsupported(os, arch)),
        };
        Ok(Self {
            os: node_os,
            arch: node_arch,
        })
    }

    /// Formato del archivo para esta plataforma.
    #[must_use]
    pub fn archive(self) -> Archive {
        if self.os == "win" {
            Archive::Zip
        } else {
            Archive::TarGz
        }
    }

    /// Nombre de la carpeta raiz dentro del archivo: `node-v22.11.0-linux-x64`.
    #[must_use]
    pub fn root_dir(self, version: Version) -> String {
        format!("node-{version}-{}-{}", self.os, self.arch)
    }

    /// Nombre del archivo oficial: `node-v22.11.0-linux-x64.tar.gz`.
    #[must_use]
    pub fn file_name(self, version: Version) -> String {
        let ext = match self.archive() {
            Archive::Zip => "zip",
            Archive::TarGz => "tar.gz",
        };
        format!("{}.{ext}", self.root_dir(version))
    }

    /// Script de `npm` (se lanza con `node`, sin pasar por `.cmd`), relativo a la instalacion.
    #[must_use]
    pub fn npm_cli(self) -> &'static str {
        if self.os == "win" {
            "node_modules/npm/bin/npm-cli.js"
        } else {
            "lib/node_modules/npm/bin/npm-cli.js"
        }
    }

    /// Script de `npx`, relativo a la instalacion.
    #[must_use]
    pub fn npx_cli(self) -> &'static str {
        if self.os == "win" {
            "node_modules/npm/bin/npx-cli.js"
        } else {
            "lib/node_modules/npm/bin/npx-cli.js"
        }
    }

    /// Ruta del ejecutable `node` relativa a la carpeta de instalacion.
    #[must_use]
    pub fn node_binary(self) -> &'static str {
        if self.os == "win" {
            "node.exe"
        } else {
            "bin/node"
        }
    }
}

fn unsupported(os: &str, arch: &str) -> Error {
    Error::UnsupportedPlatform {
        os: os.to_owned(),
        arch: arch.to_owned(),
    }
}

/// Busca en el texto de `SHASUMS256.txt` el SHA256 de `file_name`.
///
/// # Errors
/// [`Error::NoChecksum`] si el archivo no aparece, o [`Error::BadChecksum`]
/// si el valor no son 64 digitos hexadecimales.
pub fn find_checksum(shasums: &str, file_name: &str) -> Result<String> {
    let hash = shasums
        .lines()
        .filter_map(|l| l.split_once(char::is_whitespace))
        .find(|(_, name)| name.trim().trim_start_matches('*') == file_name)
        .map(|(h, _)| h.trim().to_ascii_lowercase())
        .ok_or_else(|| Error::NoChecksum(file_name.to_owned()))?;
    if hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(hash)
    } else {
        Err(Error::BadChecksum(file_name.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const V: Version = Version {
        major: 22,
        minor: 11,
        patch: 0,
    };

    #[test]
    fn maps_rust_names_to_node_names() {
        let p = Platform::from_parts("windows", "x86_64").unwrap();
        assert_eq!(p.file_name(V), "node-v22.11.0-win-x64.zip");
        assert_eq!(p.node_binary(), "node.exe");
        let p = Platform::from_parts("macos", "aarch64").unwrap();
        assert_eq!(p.file_name(V), "node-v22.11.0-darwin-arm64.tar.gz");
        assert_eq!(p.root_dir(V), "node-v22.11.0-darwin-arm64");
        assert_eq!(p.node_binary(), "bin/node");
        let p = Platform::from_parts("linux", "x86_64").unwrap();
        assert_eq!(p.file_name(V), "node-v22.11.0-linux-x64.tar.gz");
        assert_eq!(p.archive(), Archive::TarGz);
    }

    #[test]
    fn unsupported_combinations_are_errors() {
        assert!(Platform::from_parts("freebsd", "x86_64").is_err());
        assert!(Platform::from_parts("linux", "riscv64").is_err());
        assert!(Platform::current().is_ok());
    }

    const SUMS: &str = "\
aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa  node-v22.11.0-linux-x64.tar.gz
BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB  node-v22.11.0-win-x64.zip
zz  node-v22.11.0-darwin-x64.tar.gz
";

    #[test]
    fn finds_checksums_exactly_by_file_name() {
        assert_eq!(
            find_checksum(SUMS, "node-v22.11.0-linux-x64.tar.gz").unwrap(),
            "a".repeat(64)
        );
        assert_eq!(
            find_checksum(SUMS, "node-v22.11.0-win-x64.zip").unwrap(),
            "b".repeat(64)
        );
        assert!(matches!(
            find_checksum(SUMS, "node-v22.11.0-linux-x64.tar"),
            Err(Error::NoChecksum(_))
        ));
        assert!(matches!(
            find_checksum(SUMS, "node-v22.11.0-darwin-x64.tar.gz"),
            Err(Error::BadChecksum(_))
        ));
    }
}
