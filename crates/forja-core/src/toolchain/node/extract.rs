//! Extraccion segura de `.zip` y `.tar.gz`.
//!
//! Los archivos de Node traen una carpeta raiz (`node-v22.11.0-linux-x64/`) que
//! se quita. Ninguna entrada puede salir de la carpeta de destino.

use std::fs::{self, File};
use std::io;
use std::path::{Component, Path, PathBuf};

use super::{Archive, Error, Result};

/// Tope de bytes descomprimidos (Node ocupa unos 200-300 MB).
const MAX_UNPACKED: u64 = 2 * 1024 * 1024 * 1024;

/// Tope de entradas, contra archivos con millones de ficheros.
const MAX_ENTRIES: usize = 200_000;

fn io_err(path: &Path) -> impl FnOnce(io::Error) -> Error + '_ {
    move |source| Error::Io {
        path: path.to_owned(),
        source,
    }
}

/// Quita la carpeta raiz y valida el resto: solo componentes normales.
/// Devuelve `None` para la propia carpeta raiz.
fn relative_path(name: &str) -> Result<Option<PathBuf>> {
    let unsafe_entry = || Error::UnsafeEntry(name.to_owned());
    let normalized = name.replace('\\', "/");
    let mut parts = Path::new(&normalized).components();
    // Primer componente: la carpeta raiz.
    match parts.next() {
        Some(Component::Normal(_)) => {}
        None => return Ok(None),
        Some(_) => return Err(unsafe_entry()),
    }
    let mut out = PathBuf::new();
    for c in parts {
        match c {
            Component::Normal(p) => out.push(p),
            Component::CurDir => {}
            _ => return Err(unsafe_entry()),
        }
    }
    Ok(if out.as_os_str().is_empty() {
        None
    } else {
        Some(out)
    })
}

/// Un enlace simbolico solo es valido si su destino, relativo, queda dentro del arbol.
fn link_stays_inside(entry: &Path, target: &Path) -> bool {
    if target.is_absolute() || target.has_root() {
        return false;
    }
    let mut depth = i64::try_from(entry.components().count()).unwrap_or(0) - 1;
    for c in target.components() {
        match c {
            Component::Normal(_) => depth += 1,
            Component::ParentDir => depth -= 1,
            Component::CurDir => {}
            _ => return false,
        }
        if depth < 0 {
            return false;
        }
    }
    true
}

/// Extrae `archive` en `dest` quitando la carpeta raiz del archivo.
///
/// # Errors
/// [`Error::UnsafeEntry`] ante rutas o enlaces que salgan del destino,
/// [`Error::BadArchive`] si el archivo esta danado o es demasiado grande, y
/// [`Error::Io`] ante fallos de disco.
pub fn extract(archive: &Path, kind: Archive, dest: &Path) -> Result<()> {
    fs::create_dir_all(dest).map_err(io_err(dest))?;
    match kind {
        Archive::Zip => extract_zip(archive, dest),
        Archive::TarGz => extract_tar_gz(archive, dest),
    }
}

fn extract_zip(archive: &Path, dest: &Path) -> Result<()> {
    let file = File::open(archive).map_err(io_err(archive))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| Error::BadArchive(e.to_string()))?;
    if zip.len() > MAX_ENTRIES {
        return Err(Error::BadArchive("demasiadas entradas".to_owned()));
    }
    let mut total = 0u64;
    for i in 0..zip.len() {
        let mut entry = zip
            .by_index(i)
            .map_err(|e| Error::BadArchive(e.to_string()))?;
        total = total.saturating_add(entry.size());
        if total > MAX_UNPACKED {
            return Err(Error::BadArchive(
                "el contenido descomprimido es demasiado grande".to_owned(),
            ));
        }
        let name = entry
            .name()
            .map_err(|e| Error::BadArchive(e.to_string()))?
            .into_owned();
        let Some(rel) = relative_path(&name)? else {
            continue;
        };
        if entry.is_symlink() {
            return Err(Error::UnsafeEntry(name));
        }
        let target = dest.join(&rel);
        if entry.is_dir() {
            fs::create_dir_all(&target).map_err(io_err(&target))?;
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(io_err(parent))?;
        }
        let mut out = File::create(&target).map_err(io_err(&target))?;
        io::copy(&mut entry, &mut out).map_err(io_err(&target))?;
    }
    Ok(())
}

fn extract_tar_gz(archive: &Path, dest: &Path) -> Result<()> {
    let file = File::open(archive).map_err(io_err(archive))?;
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(file));
    let entries = tar
        .entries()
        .map_err(|e| Error::BadArchive(e.to_string()))?;
    let (mut total, mut count) = (0u64, 0usize);
    for entry in entries {
        let mut entry = entry.map_err(|e| Error::BadArchive(e.to_string()))?;
        count += 1;
        total = total.saturating_add(entry.size());
        if count > MAX_ENTRIES || total > MAX_UNPACKED {
            return Err(Error::BadArchive(
                "el archivo es demasiado grande".to_owned(),
            ));
        }
        let raw = entry.path_bytes().into_owned();
        let name = String::from_utf8_lossy(&raw).into_owned();
        let Some(rel) = relative_path(&name)? else {
            continue;
        };
        let kind = entry.header().entry_type();
        let target = dest.join(&rel);
        if kind.is_dir() {
            fs::create_dir_all(&target).map_err(io_err(&target))?;
            continue;
        }
        if !(kind.is_file() || kind.is_symlink()) {
            // Hardlinks, dispositivos y otros tipos no se usan en Node: se rechazan.
            return Err(Error::UnsafeEntry(name));
        }
        if kind.is_symlink() {
            let link = entry
                .link_name()
                .map_err(|e| Error::BadArchive(e.to_string()))?
                .ok_or_else(|| Error::UnsafeEntry(name.clone()))?;
            if !link_stays_inside(&rel, &link) {
                return Err(Error::UnsafeEntry(name));
            }
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(io_err(parent))?;
        }
        entry.unpack(&target).map_err(io_err(&target))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn write_zip(path: &Path, files: &[(&str, &[u8])]) {
        let mut w = zip::ZipWriter::new(File::create(path).unwrap());
        for (name, body) in files {
            w.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            w.write_all(body).unwrap();
        }
        w.finish().unwrap();
    }

    /// Construye un tar.gz escribiendo los nombres tal cual, sin validaciones de `tar`.
    fn write_tar_gz(path: &Path, entries: &[(&str, u8, &str, &[u8])]) {
        let gz =
            flate2::write::GzEncoder::new(File::create(path).unwrap(), flate2::Compression::fast());
        let mut b = tar::Builder::new(gz);
        for (name, kind, link, body) in entries {
            let mut h = tar::Header::new_gnu();
            let raw = h.as_old_mut();
            raw.name[..name.len()].copy_from_slice(name.as_bytes());
            raw.linkname[..link.len()].copy_from_slice(link.as_bytes());
            h.set_entry_type(tar::EntryType::new(*kind));
            h.set_size(body.len() as u64);
            h.set_mode(0o755);
            h.set_cksum();
            b.append(&h, *body).unwrap();
        }
        b.into_inner().unwrap().finish().unwrap();
    }

    #[test]
    fn zip_strips_root_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let z = tmp.path().join("n.zip");
        write_zip(
            &z,
            &[
                ("node-v1.0.0-win-x64/node.exe", b"exe"),
                ("node-v1.0.0-win-x64/lib/a.js", b"js"),
            ],
        );
        let dest = tmp.path().join("out");
        extract(&z, Archive::Zip, &dest).unwrap();
        assert_eq!(fs::read(dest.join("node.exe")).unwrap(), b"exe");
        assert_eq!(fs::read(dest.join("lib").join("a.js")).unwrap(), b"js");
    }

    #[test]
    fn zip_with_traversal_is_rejected_and_writes_nothing_outside() {
        let tmp = tempfile::tempdir().unwrap();
        let z = tmp.path().join("mal.zip");
        write_zip(
            &z,
            &[("root/../../evil.txt", b"x"), ("root/../evil2.txt", b"x")],
        );
        let dest = tmp.path().join("out");
        let err = extract(&z, Archive::Zip, &dest).unwrap_err();
        assert!(matches!(err, Error::UnsafeEntry(_)));
        assert!(!tmp.path().join("evil.txt").exists());
        assert!(!tmp.path().join("evil2.txt").exists());
    }

    #[test]
    fn tar_gz_strips_root_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let t = tmp.path().join("n.tar.gz");
        write_tar_gz(
            &t,
            &[
                ("node-v1/bin/node", b'0', "", b"bin"),
                ("node-v1/lib/npm.js", b'0', "", b"npm"),
            ],
        );
        let dest = tmp.path().join("out");
        extract(&t, Archive::TarGz, &dest).unwrap();
        assert_eq!(fs::read(dest.join("bin").join("node")).unwrap(), b"bin");
    }

    #[test]
    fn tar_gz_rejects_traversal_absolute_paths_and_escaping_links() {
        let tmp = tempfile::tempdir().unwrap();
        for (i, e) in [
            ("root/../../evil.txt", b'0', ""),
            ("/etc/evil.txt", b'0', ""),
            ("root/link", b'2', "../../fuera"),
            ("root/link", b'2', "/etc/passwd"),
            ("root/hard", b'1', "otra"),
        ]
        .iter()
        .enumerate()
        {
            let t = tmp.path().join(format!("mal{i}.tar.gz"));
            write_tar_gz(&t, &[(e.0, e.1, e.2, b"")]);
            let err = extract(&t, Archive::TarGz, &tmp.path().join(format!("out{i}"))).unwrap_err();
            assert!(matches!(err, Error::UnsafeEntry(_)), "caso {i}: {err}");
        }
        assert!(!tmp.path().join("evil.txt").exists());
    }

    #[test]
    fn link_check_counts_depth() {
        assert!(link_stays_inside(
            Path::new("bin/npm"),
            Path::new("../lib/npm.js")
        ));
        assert!(!link_stays_inside(
            Path::new("bin/npm"),
            Path::new("../../x")
        ));
        assert!(!link_stays_inside(Path::new("npm"), Path::new("../x")));
    }

    #[test]
    fn corrupt_archives_are_errors_not_panics() {
        let tmp = tempfile::tempdir().unwrap();
        let bad = tmp.path().join("bad");
        fs::write(&bad, b"no es un archivo comprimido").unwrap();
        assert!(extract(&bad, Archive::Zip, &tmp.path().join("a")).is_err());
        assert!(extract(&bad, Archive::TarGz, &tmp.path().join("b")).is_err());
    }
}
