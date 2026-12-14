//! Descarga de Node con verificacion SHA256. Nada se instala si el hash no coincide.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256, Sha512};

use super::{Error, Platform, Release, Result, Version, find_checksum, parse_index};

/// Origen oficial de los binarios.
pub const DEFAULT_BASE: &str = "https://nodejs.org/dist";

/// Tamaño maximo aceptado para un archivo de Node (los reales rondan 30-60 MB).
const MAX_BYTES: u64 = 400 * 1024 * 1024;

/// Hashes (hexadecimal) de lo descargado, calculados en una sola pasada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Digests {
    /// SHA256 (el que publica nodejs.org).
    pub sha256: String,
    /// SHA512 (el que publica el registro de npm).
    pub sha512: String,
}

/// Acceso a la red. Es un trait para poder probar sin conexion.
pub trait Transport {
    /// Descarga un texto (indice o lista de checksums).
    ///
    /// # Errors
    /// [`Error::Http`] ante fallos de red o respuestas que no son 200.
    fn get_text(&self, url: &str) -> Result<String>;

    /// Descarga `url` a `dest` y devuelve los hashes de lo recibido.
    ///
    /// # Errors
    /// [`Error::Http`], [`Error::TooLarge`] o [`Error::Io`].
    fn download(&self, url: &str, dest: &Path) -> Result<Digests>;
}

/// Transporte HTTPS real. Rechaza cualquier URL que no sea `https://`.
pub struct HttpTransport {
    client: reqwest::blocking::Client,
}

impl HttpTransport {
    /// Crea el cliente con plazos razonables.
    ///
    /// # Errors
    /// [`Error::Http`] si no se puede construir el cliente.
    pub fn new() -> Result<Self> {
        let client = reqwest::blocking::Client::builder()
            .https_only(true)
            .connect_timeout(Duration::from_secs(30))
            .timeout(Duration::from_secs(900))
            .user_agent(concat!("forja/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| Error::Http(e.to_string()))?;
        Ok(Self { client })
    }

    fn get(&self, url: &str) -> Result<reqwest::blocking::Response> {
        let resp = self
            .client
            .get(url)
            .send()
            .map_err(|e| Error::Http(e.to_string()))?;
        if resp.status().is_success() {
            Ok(resp)
        } else {
            Err(Error::Http(format!("{url}: HTTP {}", resp.status())))
        }
    }
}

/// Escribe en un archivo y calcula los hashes de lo escrito.
struct HashingWriter<W: Write> {
    inner: W,
    sha256: Sha256,
    sha512: Sha512,
}

impl<W: Write> Write for HashingWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.sha256.update(&buf[..n]);
        self.sha512.update(&buf[..n]);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// Copia `source` a `dest` con tope de tamaño y devuelve los hashes.
pub(crate) fn copy_hashed(source: impl Read, dest: &Path) -> Result<Digests> {
    let io_err = |source| Error::Io {
        path: dest.to_owned(),
        source,
    };
    let mut writer = HashingWriter {
        inner: File::create(dest).map_err(io_err)?,
        sha256: Sha256::new(),
        sha512: Sha512::new(),
    };
    // Se lee un byte de mas para detectar que se paso del limite.
    let copied = io::copy(&mut source.take(MAX_BYTES + 1), &mut writer).map_err(io_err)?;
    writer.flush().map_err(io_err)?;
    if copied > MAX_BYTES {
        drop(writer);
        let _ = fs::remove_file(dest);
        return Err(Error::TooLarge(MAX_BYTES));
    }
    Ok(Digests {
        sha256: hex::encode(writer.sha256.finalize()),
        sha512: hex::encode(writer.sha512.finalize()),
    })
}

impl Transport for HttpTransport {
    fn get_text(&self, url: &str) -> Result<String> {
        self.get(url)?
            .text()
            .map_err(|e| Error::Http(e.to_string()))
    }

    fn download(&self, url: &str, dest: &Path) -> Result<Digests> {
        let resp = self.get(url)?;
        copy_hashed(resp, dest)
    }
}

/// Origen de las descargas (configurable para pruebas).
#[derive(Debug, Clone)]
pub struct Dist {
    base: String,
}

impl Default for Dist {
    fn default() -> Self {
        Self {
            base: DEFAULT_BASE.to_owned(),
        }
    }
}

impl Dist {
    /// Origen alternativo (solo para pruebas).
    #[must_use]
    pub fn with_base(base: impl Into<String>) -> Self {
        Self { base: base.into() }
    }

    fn index_url(&self) -> String {
        format!("{}/index.json", self.base)
    }

    fn shasums_url(&self, version: Version) -> String {
        format!("{}/{version}/SHASUMS256.txt", self.base)
    }

    fn file_url(&self, version: Version, file_name: &str) -> String {
        format!("{}/{version}/{file_name}", self.base)
    }
}

/// Descarga y interpreta el indice de versiones.
///
/// # Errors
/// Errores de red o [`Error::BadIndex`].
pub fn fetch_index(transport: &dyn Transport, dist: &Dist) -> Result<Vec<Release>> {
    parse_index(&transport.get_text(&dist.index_url())?)
}

/// Descarga el archivo oficial de `version` a `dest_dir` y verifica su SHA256
/// contra `SHASUMS256.txt`. Si no coincide, borra el archivo y falla.
///
/// # Errors
/// [`Error::ChecksumMismatch`] ante un hash distinto, y errores de red, de
/// formato del checksum o de disco.
pub fn download_verified(
    transport: &dyn Transport,
    dist: &Dist,
    version: Version,
    platform: Platform,
    dest_dir: &Path,
) -> Result<PathBuf> {
    let file_name = platform.file_name(version);
    let shasums = transport.get_text(&dist.shasums_url(version))?;
    let expected = find_checksum(&shasums, &file_name)?;

    fs::create_dir_all(dest_dir).map_err(|source| Error::Io {
        path: dest_dir.to_owned(),
        source,
    })?;
    let path = dest_dir.join(&file_name);
    let actual = transport
        .download(&dist.file_url(version, &file_name), &path)?
        .sha256;
    if actual != expected {
        let _ = fs::remove_file(&path);
        return Err(Error::ChecksumMismatch {
            file: file_name,
            expected,
            actual,
        });
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    /// Transporte falso: URL -> contenido.
    struct Fake(HashMap<String, Vec<u8>>);

    impl Transport for Fake {
        fn get_text(&self, url: &str) -> Result<String> {
            let b = self
                .0
                .get(url)
                .ok_or_else(|| Error::Http(format!("404 {url}")))?;
            Ok(String::from_utf8(b.clone()).unwrap())
        }

        fn download(&self, url: &str, dest: &Path) -> Result<crate::toolchain::node::Digests> {
            let b = self
                .0
                .get(url)
                .ok_or_else(|| Error::Http(format!("404 {url}")))?;
            copy_hashed(b.as_slice(), dest)
        }
    }

    const V: Version = Version {
        major: 22,
        minor: 11,
        patch: 0,
    };

    fn setup(published_hash: &str, body: &[u8]) -> (Fake, Dist, Platform) {
        let platform = Platform::from_parts("linux", "x86_64").unwrap();
        let dist = Dist::with_base("https://fake/dist");
        let name = platform.file_name(V);
        let mut m = HashMap::new();
        m.insert(
            dist.shasums_url(V),
            format!("{published_hash}  {name}\n").into_bytes(),
        );
        m.insert(dist.file_url(V, &name), body.to_vec());
        (Fake(m), dist, platform)
    }

    #[test]
    fn matching_checksum_keeps_the_file() {
        let body = b"contenido de node";
        let good = hex::encode(Sha256::digest(body));
        let (fake, dist, platform) = setup(&good, body);
        let dir = tempfile::tempdir().unwrap();
        let path = download_verified(&fake, &dist, V, platform, dir.path()).unwrap();
        assert_eq!(fs::read(path).unwrap(), body);
    }

    #[test]
    fn mismatching_checksum_deletes_the_file_and_fails() {
        let (fake, dist, platform) = setup(&"0".repeat(64), b"manipulado");
        let dir = tempfile::tempdir().unwrap();
        let err = download_verified(&fake, &dist, V, platform, dir.path()).unwrap_err();
        assert!(matches!(err, Error::ChecksumMismatch { .. }));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn missing_checksum_entry_fails_before_downloading() {
        let platform = Platform::from_parts("linux", "x86_64").unwrap();
        let dist = Dist::with_base("https://fake/dist");
        let mut m = HashMap::new();
        m.insert(dist.shasums_url(V), b"".to_vec());
        let dir = tempfile::tempdir().unwrap();
        let err = download_verified(&Fake(m), &dist, V, platform, dir.path()).unwrap_err();
        assert!(matches!(err, Error::NoChecksum(_)));
    }

    #[test]
    fn index_is_fetched_and_parsed() {
        let dist = Dist::with_base("https://fake/dist");
        let mut m = HashMap::new();
        m.insert(
            dist.index_url(),
            br#"[{"version":"v22.11.0","lts":"Jod"}]"#.to_vec(),
        );
        let releases = fetch_index(&Fake(m), &dist).unwrap();
        assert_eq!(releases.len(), 1);
        assert!(releases[0].is_lts());
    }

    #[test]
    fn http_transport_refuses_plain_http() {
        let t = HttpTransport::new().unwrap();
        let err = t.get_text("http://nodejs.org/dist/index.json").unwrap_err();
        assert!(matches!(err, Error::Http(_)));
    }
}
