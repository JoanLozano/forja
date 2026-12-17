//! Lectura y guardado de archivos de texto para el editor.
//!
//! El texto se entrega con saltos `\n`; al guardar se restauran el fin de linea y la
//! marca BOM originales para no ensuciar el diff de git.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::error::{Error, Result};

/// Tamano maximo de archivo que abre el editor.
pub const MAX_FILE_SIZE: u64 = 50 * 1024 * 1024;

/// Bytes iniciales en los que se buscan nulos para detectar binarios (como git).
const BINARY_SNIFF: usize = 8000;

const BOM: &[u8] = b"\xEF\xBB\xBF";

/// Fin de linea de un archivo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineEnding {
    /// `\n`.
    Lf,
    /// `\r\n`.
    CrLf,
}

impl LineEnding {
    /// Fin de linea mayoritario de `text`; `Lf` si no hay saltos.
    #[must_use]
    pub fn detect(text: &str) -> Self {
        let lines = text.matches('\n').count();
        let crlf = text.matches("\r\n").count();
        if crlf * 2 > lines {
            Self::CrLf
        } else {
            Self::Lf
        }
    }

    /// Nombre corto para la barra de estado.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Lf => "LF",
            Self::CrLf => "CRLF",
        }
    }
}

/// Huella del archivo en disco, para saber si alguien lo cambio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DiskStamp {
    modified: Option<SystemTime>,
    len: u64,
}

impl DiskStamp {
    fn of(meta: &fs::Metadata) -> Self {
        Self {
            modified: meta.modified().ok(),
            len: meta.len(),
        }
    }
}

/// Archivo abierto en el editor. No guarda el texto: eso lo hace el editor.
#[derive(Debug, Clone)]
pub struct Document {
    path: PathBuf,
    line_ending: LineEnding,
    bom: bool,
    stamp: DiskStamp,
}

impl Document {
    /// Lee `path` y devuelve el documento y su texto con saltos `\n`.
    ///
    /// # Errors
    ///
    /// [`Error::TooLarge`], [`Error::Binary`], [`Error::NotUtf8`] o [`Error::Io`].
    pub fn open(path: impl Into<PathBuf>) -> Result<(Self, String)> {
        let path = path.into();
        let meta = fs::metadata(&path).map_err(|e| Error::io(&path, e))?;
        if meta.len() > MAX_FILE_SIZE {
            return Err(Error::TooLarge {
                path,
                size: meta.len(),
                max: MAX_FILE_SIZE,
            });
        }
        let bytes = fs::read(&path).map_err(|e| Error::io(&path, e))?;
        let (bom, body) = match bytes.strip_prefix(BOM) {
            Some(rest) => (true, rest),
            None => (false, bytes.as_slice()),
        };
        if body[..body.len().min(BINARY_SNIFF)].contains(&0) {
            return Err(Error::Binary(path));
        }
        let Ok(text) = std::str::from_utf8(body) else {
            return Err(Error::NotUtf8(path));
        };
        let line_ending = LineEnding::detect(text);
        let text = text.replace("\r\n", "\n");
        let doc = Self {
            path,
            line_ending,
            bom,
            stamp: DiskStamp::of(&meta),
        };
        Ok((doc, text))
    }

    /// Ruta del archivo.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Nombre del archivo para la pestana.
    #[must_use]
    pub fn name(&self) -> String {
        self.path.file_name().map_or_else(
            || self.path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        )
    }

    /// Fin de linea con el que se guardara.
    #[must_use]
    pub fn line_ending(&self) -> LineEnding {
        self.line_ending
    }

    /// Si el archivo en disco ya no es el que se leyo o guardo por ultima vez.
    /// Un archivo borrado cuenta como cambiado.
    #[must_use]
    pub fn changed_on_disk(&self) -> bool {
        fs::metadata(&self.path).map_or(true, |m| DiskStamp::of(&m) != self.stamp)
    }

    /// Guarda `text` (con saltos `\n`) restaurando el fin de linea y el BOM.
    ///
    /// Escribe a un temporal en la misma carpeta y lo renombra encima, asi un corte
    /// a medias nunca deja el archivo a medio escribir. Si el archivo cambio en
    /// disco y `force` es falso, no escribe nada.
    ///
    /// # Errors
    ///
    /// [`Error::ChangedOnDisk`] o [`Error::Io`].
    pub fn save(&mut self, text: &str, force: bool) -> Result<()> {
        if !force && self.path.exists() && self.changed_on_disk() {
            return Err(Error::ChangedOnDisk(self.path.clone()));
        }
        let body = match self.line_ending {
            LineEnding::Lf => text.to_owned(),
            LineEnding::CrLf => text.replace("\r\n", "\n").replace('\n', "\r\n"),
        };
        let tmp = self.temp_path();
        let result = self.write_atomic(&tmp, body.as_bytes());
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        result?;
        let meta = fs::metadata(&self.path).map_err(|e| Error::io(&self.path, e))?;
        self.stamp = DiskStamp::of(&meta);
        Ok(())
    }

    fn temp_path(&self) -> PathBuf {
        let mut name = std::ffi::OsString::from(".");
        name.push(self.path.file_name().unwrap_or_default());
        name.push(".forja-tmp");
        self.path.with_file_name(name)
    }

    fn write_atomic(&self, tmp: &Path, body: &[u8]) -> Result<()> {
        let mut file = fs::File::create(tmp).map_err(|e| Error::io(tmp, e))?;
        if self.bom {
            file.write_all(BOM).map_err(|e| Error::io(tmp, e))?;
        }
        file.write_all(body).map_err(|e| Error::io(tmp, e))?;
        file.sync_all().map_err(|e| Error::io(tmp, e))?;
        drop(file);
        // Conserva permisos (por ejemplo el bit de ejecucion en Unix).
        if let Ok(meta) = fs::metadata(&self.path) {
            fs::set_permissions(tmp, meta.permissions()).map_err(|e| Error::io(tmp, e))?;
        }
        fs::rename(tmp, &self.path).map_err(|e| Error::io(&self.path, e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
        let path = dir.join(name);
        fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn crlf_round_trip_is_byte_identical() {
        let dir = tempfile::tempdir().unwrap();
        let original = b"uno\r\ndos\r\ntres\r\n";
        let path = write(dir.path(), "a.txt", original);
        let (mut doc, text) = Document::open(&path).unwrap();
        assert_eq!(text, "uno\ndos\ntres\n");
        assert_eq!(doc.line_ending(), LineEnding::CrLf);
        doc.save(&text, false).unwrap();
        assert_eq!(fs::read(&path).unwrap(), original);
    }

    #[test]
    fn lf_and_bom_are_preserved() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(dir.path(), "a.rs", b"\xEF\xBB\xBFfn main() {}\n");
        let (mut doc, text) = Document::open(&path).unwrap();
        assert_eq!(text, "fn main() {}\n");
        assert_eq!(doc.line_ending(), LineEnding::Lf);
        doc.save("fn main() { println!(\"ñ\"); }\n", false).unwrap();
        assert_eq!(
            fs::read(&path).unwrap(),
            "\u{feff}fn main() { println!(\"ñ\"); }\n".as_bytes()
        );
        assert!(!dir.path().join(".a.rs.forja-tmp").exists());
    }

    #[test]
    fn detects_majority_line_ending() {
        assert_eq!(LineEnding::detect("a\r\nb\r\nc\n"), LineEnding::CrLf);
        assert_eq!(LineEnding::detect("a\nb\nc\r\n"), LineEnding::Lf);
        assert_eq!(LineEnding::detect("sin saltos"), LineEnding::Lf);
    }

    #[test]
    fn rejects_binary_non_utf8_and_huge_files() {
        let dir = tempfile::tempdir().unwrap();
        let bin = write(dir.path(), "a.png", b"\x89PNG\r\n\x1a\n\0\0\0");
        assert!(matches!(Document::open(&bin), Err(Error::Binary(_))));
        let latin1 = write(dir.path(), "b.txt", b"caf\xe9\n");
        assert!(matches!(Document::open(&latin1), Err(Error::NotUtf8(_))));
        let missing = dir.path().join("nada.txt");
        assert!(matches!(Document::open(&missing), Err(Error::Io { .. })));

        let big = dir.path().join("big.txt");
        let file = fs::File::create(&big).unwrap();
        file.set_len(MAX_FILE_SIZE + 1).unwrap();
        assert!(matches!(Document::open(&big), Err(Error::TooLarge { .. })));
    }

    #[test]
    fn refuses_to_overwrite_external_changes_unless_forced() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(dir.path(), "a.txt", b"uno\n");
        let (mut doc, _) = Document::open(&path).unwrap();
        assert!(!doc.changed_on_disk());

        // Otro programa cambia el archivo (distinto tamano: no depende del reloj).
        fs::write(&path, b"cambiado fuera\n").unwrap();
        assert!(doc.changed_on_disk());
        assert!(matches!(
            doc.save("mio\n", false),
            Err(Error::ChangedOnDisk(_))
        ));
        assert_eq!(fs::read(&path).unwrap(), b"cambiado fuera\n");

        doc.save("mio\n", true).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"mio\n");
        assert!(!doc.changed_on_disk());
    }

    #[test]
    fn saving_a_deleted_file_recreates_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(dir.path(), "a.txt", b"uno\n");
        let (mut doc, _) = Document::open(&path).unwrap();
        fs::remove_file(&path).unwrap();
        assert!(doc.changed_on_disk());
        doc.save("uno\n", false).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"uno\n");
    }
}
