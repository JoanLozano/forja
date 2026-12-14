//! Instalacion de Node en la carpeta de datos de la app.
//!
//! Estructura: `<raiz>/<version>/` (por ejemplo `v22.11.0/`). La instalacion es
//! atomica: se prepara en una carpeta temporal y solo se renombra al final.

use std::fs;
use std::path::{Path, PathBuf};

use directories::ProjectDirs;

use super::{
    Dist, Error, Platform, Result, Spec, Transport, Version, download_verified, extract,
    fetch_index, resolve,
};

/// Resultado de una instalacion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    /// Version instalada.
    pub version: Version,
    /// Carpeta de instalacion.
    pub dir: PathBuf,
    /// Ruta del ejecutable `node`.
    pub node_binary: PathBuf,
    /// `true` si ya estaba instalada y no se descargo nada.
    pub already_present: bool,
}

/// Gestiona las versiones de Node de Forja.
pub struct NodeInstaller<T: Transport> {
    root: PathBuf,
    transport: T,
    dist: Dist,
    platform: Platform,
}

/// Borra una carpeta temporal al salir, haya salido bien o mal.
struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl<T: Transport> NodeInstaller<T> {
    /// Carpeta por defecto: `<datos del usuario>/forja/toolchains/node`.
    ///
    /// # Errors
    /// [`Error::NoDataDir`] si el sistema no indica la carpeta de datos.
    pub fn default_root() -> Result<PathBuf> {
        ProjectDirs::from("", "", "forja")
            .map(|d| d.data_dir().join("toolchains").join("node"))
            .ok_or(Error::NoDataDir)
    }

    /// Crea el gestor para una raiz, un transporte y una plataforma.
    #[must_use]
    pub fn new(root: PathBuf, transport: T, dist: Dist, platform: Platform) -> Self {
        Self {
            root,
            transport,
            dist,
            platform,
        }
    }

    /// Carpeta donde vive (o viviria) una version.
    #[must_use]
    pub fn dir_of(&self, version: Version) -> PathBuf {
        self.root.join(version.to_string())
    }

    fn binary_of(&self, version: Version) -> PathBuf {
        self.dir_of(version).join(self.platform.node_binary())
    }

    /// Versiones instaladas y completas, de la mas antigua a la mas reciente.
    ///
    /// # Errors
    /// [`Error::Io`] si no se puede leer la carpeta raiz.
    pub fn installed(&self) -> Result<Vec<Version>> {
        let entries = match fs::read_dir(&self.root) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => {
                return Err(Error::Io {
                    path: self.root.clone(),
                    source,
                });
            }
        };
        let mut versions: Vec<Version> = entries
            .filter_map(std::result::Result::ok)
            .filter_map(|e| e.file_name().to_str()?.parse().ok())
            .filter(|v| self.binary_of(*v).is_file())
            .collect();
        versions.sort();
        Ok(versions)
    }

    /// Resuelve una especificacion a una version concreta publicada.
    ///
    /// # Errors
    /// Errores de red o [`Error::NoMatch`].
    pub fn resolve(&self, spec: Spec) -> Result<Version> {
        if let Spec::Exact(v) = spec {
            return Ok(v);
        }
        resolve(spec, &fetch_index(&self.transport, &self.dist)?)
    }

    /// Instala una version concreta si no esta ya instalada.
    ///
    /// # Errors
    /// [`Error::ChecksumMismatch`] si la descarga no coincide con el SHA256
    /// publicado; no deja nada instalado. Tambien errores de red y de disco.
    pub fn install_version(&self, version: Version) -> Result<Installed> {
        let done = |already_present| Installed {
            version,
            dir: self.dir_of(version),
            node_binary: self.binary_of(version),
            already_present,
        };
        if self.binary_of(version).is_file() {
            return Ok(done(true));
        }

        let io = |path: &Path| {
            let path = path.to_owned();
            move |source| Error::Io { path, source }
        };
        fs::create_dir_all(&self.root).map_err(io(&self.root))?;
        let tmp = TempDir(
            self.root
                .join(format!(".tmp-{version}-{}", std::process::id())),
        );
        let _ = fs::remove_dir_all(&tmp.0);
        fs::create_dir_all(&tmp.0).map_err(io(&tmp.0))?;

        let archive =
            download_verified(&self.transport, &self.dist, version, self.platform, &tmp.0)?;
        let unpacked = tmp.0.join("unpacked");
        extract(&archive, self.platform.archive(), &unpacked)?;
        if !unpacked.join(self.platform.node_binary()).is_file() {
            return Err(Error::MissingBinary);
        }

        let target = self.dir_of(version);
        // Una carpeta a medias de un intento anterior no cuenta como instalada.
        let _ = fs::remove_dir_all(&target);
        fs::rename(&unpacked, &target).map_err(io(&target))?;
        Ok(done(false))
    }

    /// Resuelve e instala.
    ///
    /// # Errors
    /// Ver [`Self::resolve`] y [`Self::install_version`].
    pub fn install(&self, spec: Spec) -> Result<Installed> {
        self.install_version(self.resolve(spec)?)
    }

    /// Borra una version instalada.
    ///
    /// # Errors
    /// [`Error::NotInstalled`] si no existe, o [`Error::Io`].
    pub fn uninstall(&self, version: Version) -> Result<()> {
        let dir = self.dir_of(version);
        if !dir.is_dir() {
            return Err(Error::NotInstalled(version));
        }
        fs::remove_dir_all(&dir).map_err(|source| Error::Io { path: dir, source })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::io::Write;

    use sha2::{Digest, Sha256};

    use super::*;

    const V: Version = Version {
        major: 22,
        minor: 11,
        patch: 0,
    };

    struct Fake(HashMap<String, Vec<u8>>);

    impl Transport for Fake {
        fn get_text(&self, url: &str) -> Result<String> {
            let b = self
                .0
                .get(url)
                .ok_or_else(|| Error::Http(format!("404 {url}")))?;
            Ok(String::from_utf8(b.clone()).unwrap())
        }

        fn download(&self, url: &str, dest: &Path) -> Result<String> {
            let b = self
                .0
                .get(url)
                .ok_or_else(|| Error::Http(format!("404 {url}")))?;
            fs::write(dest, b).unwrap();
            Ok(hex::encode(Sha256::digest(b)))
        }
    }

    fn node_tar_gz(with_binary: bool) -> Vec<u8> {
        let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        let mut b = tar::Builder::new(gz);
        let path = if with_binary {
            "node-v22.11.0-linux-x64/bin/node"
        } else {
            "node-v22.11.0-linux-x64/README"
        };
        let mut h = tar::Header::new_gnu();
        h.set_size(4);
        h.set_mode(0o755);
        h.set_cksum();
        b.append_data(&mut h, path, &b"node"[..]).unwrap();
        let mut gz = b.into_inner().unwrap();
        gz.flush().unwrap();
        gz.finish().unwrap()
    }

    fn installer(root: &Path, published: Option<&str>, archive: &[u8]) -> NodeInstaller<Fake> {
        let platform = Platform::from_parts("linux", "x86_64").unwrap();
        let dist = Dist::with_base("https://fake/dist");
        let name = platform.file_name(V);
        let hash = published.map_or_else(|| hex::encode(Sha256::digest(archive)), str::to_owned);
        let mut m = HashMap::new();
        m.insert(
            "https://fake/dist/v22.11.0/SHASUMS256.txt".to_owned(),
            format!("{hash}  {name}\n").into_bytes(),
        );
        m.insert(
            format!("https://fake/dist/v22.11.0/{name}"),
            archive.to_vec(),
        );
        m.insert(
            "https://fake/dist/index.json".to_owned(),
            br#"[{"version":"v22.11.0","lts":"Jod"},{"version":"v23.0.0","lts":false}]"#.to_vec(),
        );
        NodeInstaller::new(root.to_owned(), Fake(m), dist, platform)
    }

    #[test]
    fn installs_lists_reinstalls_and_uninstalls() {
        let tmp = tempfile::tempdir().unwrap();
        let inst = installer(tmp.path(), None, &node_tar_gz(true));
        assert_eq!(inst.installed().unwrap().len(), 0);

        let first = inst.install("lts".parse().unwrap()).unwrap();
        assert_eq!(first.version, V);
        assert!(!first.already_present);
        assert!(first.node_binary.is_file());
        assert_eq!(inst.installed().unwrap(), [V]);

        assert!(inst.install("22".parse().unwrap()).unwrap().already_present);

        inst.uninstall(V).unwrap();
        assert_eq!(inst.installed().unwrap().len(), 0);
        assert!(matches!(inst.uninstall(V), Err(Error::NotInstalled(_))));
    }

    #[test]
    fn bad_checksum_installs_nothing_and_leaves_no_residue() {
        let tmp = tempfile::tempdir().unwrap();
        let inst = installer(tmp.path(), Some(&"0".repeat(64)), &node_tar_gz(true));
        let err = inst.install_version(V).unwrap_err();
        assert!(matches!(err, Error::ChecksumMismatch { .. }));
        assert_eq!(inst.installed().unwrap().len(), 0);
        assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 0);
    }

    #[test]
    fn archive_without_node_binary_is_rejected_without_residue() {
        let tmp = tempfile::tempdir().unwrap();
        let inst = installer(tmp.path(), None, &node_tar_gz(false));
        assert!(matches!(inst.install_version(V), Err(Error::MissingBinary)));
        assert_eq!(inst.installed().unwrap().len(), 0);
        assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 0);
    }

    #[test]
    fn exact_spec_does_not_need_the_index() {
        let tmp = tempfile::tempdir().unwrap();
        let inst = installer(tmp.path(), None, &node_tar_gz(true));
        assert_eq!(inst.resolve("22.11.0".parse().unwrap()).unwrap(), V);
    }

    #[test]
    fn foreign_folders_are_ignored_when_listing() {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("no-es-version")).unwrap();
        fs::create_dir_all(tmp.path().join("v22.11.0")).unwrap();
        let inst = installer(tmp.path(), None, &node_tar_gz(true));
        assert_eq!(inst.installed().unwrap().len(), 0);
    }
}
