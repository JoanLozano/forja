//! Instalacion de pnpm en la carpeta de datos de la app (atomica y verificada).
//!
//! Estructura: `<raiz>/<version>/` con el contenido del paquete (`bin/pnpm.cjs`, `dist/`...).

use std::fs;
use std::path::{Path, PathBuf};

use directories::ProjectDirs;

use super::{Error, PnpmSpec, Registry, Result};
use crate::toolchain::node::{self, Archive, Transport, Version};

/// Script de entrada de pnpm, relativo a la carpeta de la version.
const ENTRY: &str = "bin/pnpm.cjs";

/// Carpeta por defecto: `<datos del usuario>/forja/toolchains/pnpm`.
///
/// # Errors
/// [`node::Error::NoDataDir`] si el sistema no indica la carpeta de datos.
pub fn default_root() -> Result<PathBuf> {
    ProjectDirs::from("", "", "forja")
        .map(|d| d.data_dir().join("toolchains").join("pnpm"))
        .ok_or(Error::Download(node::Error::NoDataDir))
}

/// Script `pnpm.cjs` de una version (se ejecuta con `node`).
#[must_use]
pub fn entry_script(root: &Path, version: Version) -> PathBuf {
    root.join(version.to_string()).join(ENTRY)
}

/// Versiones instaladas y completas en `root`, de la mas antigua a la mas reciente.
///
/// # Errors
/// Error de E/S si no se puede leer la carpeta raiz.
pub fn installed_in(root: &Path) -> Result<Vec<Version>> {
    let entries = match fs::read_dir(root) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => {
            return Err(Error::Download(node::Error::Io {
                path: root.to_owned(),
                source,
            }));
        }
    };
    let mut versions: Vec<Version> = entries
        .filter_map(std::result::Result::ok)
        .filter_map(|e| e.file_name().to_str()?.parse().ok())
        .filter(|v| entry_script(root, *v).is_file())
        .collect();
    versions.sort();
    Ok(versions)
}

/// Resultado de una instalacion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    /// Version instalada.
    pub version: Version,
    /// Carpeta de instalacion.
    pub dir: PathBuf,
    /// `true` si ya estaba instalada y no se descargo nada.
    pub already_present: bool,
}

/// Gestiona las versiones de pnpm de Forja.
pub struct PnpmInstaller<T: Transport> {
    root: PathBuf,
    transport: T,
    registry: Registry,
}

/// Borra una carpeta temporal al salir, haya salido bien o mal.
struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl<T: Transport> PnpmInstaller<T> {
    /// Crea el gestor para una raiz, un transporte y un registro.
    #[must_use]
    pub fn new(root: PathBuf, transport: T, registry: Registry) -> Self {
        Self {
            root,
            transport,
            registry,
        }
    }

    /// Versiones instaladas, de la mas antigua a la mas reciente.
    ///
    /// # Errors
    /// Error de E/S si no se puede leer la carpeta raiz.
    pub fn installed(&self) -> Result<Vec<Version>> {
        installed_in(&self.root)
    }

    /// Resuelve lo pedido contra el registro, sin instalar.
    ///
    /// # Errors
    /// Errores de red, de formato o [`Error::NoMatch`].
    pub fn resolve(&self, spec: &PnpmSpec) -> Result<Version> {
        Ok(self.registry.fetch_release(&self.transport, spec)?.version)
    }

    /// Resuelve e instala. Si ya esta instalada, no descarga nada.
    ///
    /// # Errors
    /// Un SHA512 distinto al publicado da `Download(ChecksumMismatch)` y no deja
    /// nada instalado. Tambien errores de red, de formato y de disco.
    pub fn install(&self, spec: &PnpmSpec) -> Result<Installed> {
        let release = self.registry.fetch_release(&self.transport, spec)?;
        let version = release.version;
        let dir = self.root.join(version.to_string());
        let done = |already_present| Installed {
            version,
            dir: dir.clone(),
            already_present,
        };
        if entry_script(&self.root, version).is_file() {
            return Ok(done(true));
        }

        let io = |path: &Path| {
            let path = path.to_owned();
            move |source| Error::Download(node::Error::Io { path, source })
        };
        fs::create_dir_all(&self.root).map_err(io(&self.root))?;
        let tmp = TempDir(
            self.root
                .join(format!(".tmp-{version}-{}", std::process::id())),
        );
        let _ = fs::remove_dir_all(&tmp.0);
        fs::create_dir_all(&tmp.0).map_err(io(&tmp.0))?;

        let archive = tmp.0.join(format!("pnpm-{version}.tgz"));
        let digests = self.transport.download(&release.tarball, &archive)?;
        if digests.sha512 != release.sha512 {
            return Err(Error::Download(node::Error::ChecksumMismatch {
                file: format!("pnpm-{version}.tgz"),
                expected: release.sha512,
                actual: digests.sha512,
            }));
        }

        let unpacked = tmp.0.join("unpacked");
        node::extract(&archive, Archive::TarGz, &unpacked)?;
        if !unpacked.join(ENTRY).is_file() {
            return Err(Error::Download(node::Error::MissingBinary));
        }

        // Una carpeta a medias de un intento anterior no cuenta como instalada.
        let _ = fs::remove_dir_all(&dir);
        fs::rename(&unpacked, &dir).map_err(io(&dir))?;
        Ok(done(false))
    }

    /// Borra una version instalada.
    ///
    /// # Errors
    /// [`node::Error::NotInstalled`] si no existe, o error de E/S.
    pub fn uninstall(&self, version: Version) -> Result<()> {
        let dir = self.root.join(version.to_string());
        if !dir.is_dir() {
            return Err(Error::Download(node::Error::NotInstalled(version)));
        }
        fs::remove_dir_all(&dir)
            .map_err(|source| Error::Download(node::Error::Io { path: dir, source }))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::io::Write;

    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use sha2::{Digest, Sha512};

    use super::*;
    use crate::toolchain::node::Digests;

    const REG: &str = "https://registry.npmjs.org";

    struct Fake(HashMap<String, Vec<u8>>);

    impl Transport for Fake {
        fn get_text(&self, url: &str) -> node::Result<String> {
            let b = self
                .0
                .get(url)
                .ok_or_else(|| node::Error::Http(format!("404 {url}")))?;
            Ok(String::from_utf8(b.clone()).unwrap())
        }

        fn download(&self, url: &str, dest: &Path) -> node::Result<Digests> {
            let b = self
                .0
                .get(url)
                .ok_or_else(|| node::Error::Http(format!("404 {url}")))?;
            node::download::copy_hashed(b.as_slice(), dest)
        }
    }

    fn pnpm_tgz(with_entry: bool) -> Vec<u8> {
        let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        let mut b = tar::Builder::new(gz);
        let path = if with_entry {
            "package/bin/pnpm.cjs"
        } else {
            "package/README.md"
        };
        let mut h = tar::Header::new_gnu();
        h.set_size(5);
        h.set_mode(0o644);
        h.set_cksum();
        b.append_data(&mut h, path, &b"pnpm!"[..]).unwrap();
        let mut gz = b.into_inner().unwrap();
        gz.flush().unwrap();
        gz.finish().unwrap()
    }

    fn installer(root: &Path, published: Option<&[u8]>, tgz: &[u8]) -> PnpmInstaller<Fake> {
        let hash = Sha512::digest(published.unwrap_or(tgz));
        let doc = format!(
            r#"{{"version":"10.4.1","dist":{{"tarball":"{REG}/pnpm/-/pnpm-10.4.1.tgz","integrity":"sha512-{}"}}}}"#,
            STANDARD.encode(hash)
        );
        let mut m = HashMap::new();
        m.insert(format!("{REG}/pnpm/10.4.1"), doc.into_bytes());
        m.insert(format!("{REG}/pnpm/-/pnpm-10.4.1.tgz"), tgz.to_vec());
        PnpmInstaller::new(root.to_owned(), Fake(m), Registry::default())
    }

    fn spec() -> PnpmSpec {
        "10.4.1".parse().unwrap()
    }

    #[test]
    fn installs_lists_reinstalls_and_uninstalls() {
        let tmp = tempfile::tempdir().unwrap();
        let inst = installer(tmp.path(), None, &pnpm_tgz(true));
        assert_eq!(inst.installed().unwrap().len(), 0);

        let first = inst.install(&spec()).unwrap();
        assert!(!first.already_present);
        assert_eq!(fs::read(first.dir.join("bin/pnpm.cjs")).unwrap(), b"pnpm!");
        assert_eq!(inst.installed().unwrap(), [Version::new(10, 4, 1)]);
        assert!(entry_script(tmp.path(), Version::new(10, 4, 1)).is_file());

        assert!(inst.install(&spec()).unwrap().already_present);
        inst.uninstall(Version::new(10, 4, 1)).unwrap();
        assert_eq!(inst.installed().unwrap().len(), 0);
        assert!(inst.uninstall(Version::new(10, 4, 1)).is_err());
    }

    #[test]
    fn tampered_download_is_rejected_without_residue() {
        let tmp = tempfile::tempdir().unwrap();
        // El registro publica el hash de otro contenido.
        let inst = installer(tmp.path(), Some(b"otro contenido"), &pnpm_tgz(true));
        let err = inst.install(&spec()).unwrap_err();
        assert!(matches!(
            err,
            Error::Download(node::Error::ChecksumMismatch { .. })
        ));
        assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 0);
    }

    #[test]
    fn package_without_entry_script_is_rejected_without_residue() {
        let tmp = tempfile::tempdir().unwrap();
        let inst = installer(tmp.path(), None, &pnpm_tgz(false));
        assert!(matches!(
            inst.install(&spec()),
            Err(Error::Download(node::Error::MissingBinary))
        ));
        assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 0);
    }

    #[test]
    fn half_installed_or_foreign_folders_are_ignored() {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("10.0.0")).unwrap();
        fs::create_dir_all(tmp.path().join("v10.1.0")).unwrap();
        fs::create_dir_all(tmp.path().join("no-version")).unwrap();
        assert_eq!(installed_in(tmp.path()).unwrap().len(), 0);
    }
}
