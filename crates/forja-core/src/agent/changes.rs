//! Cambios del agente en la sesion: que archivos toco y como estaban antes.
//!
//! El adaptador de Claude escribe con su propio CLI, asi que Forja no ve la
//! escritura: guarda una copia de cada archivo la primera vez que una herramienta
//! anuncia que lo va a cambiar y, cuando se piden los cambios, compara esa copia
//! con el disco. Si la copia llega tarde (el agente ya escribio), la reconstruye con
//! el fragmento anterior y el nuevo que anuncio la herramienta.

use std::path::{Path, PathBuf};

use similar::TextDiff;

use super::FileDiff;
use crate::workspace::Document;

/// Archivos que el agente ha anunciado que cambia, con su texto de antes.
#[derive(Debug, Default)]
pub struct Changes {
    tracked: Vec<Tracked>,
}

#[derive(Debug)]
struct Tracked {
    path: PathBuf,
    /// Texto antes del primer cambio; `None` si no existia.
    before: Option<String>,
}

/// Un archivo cambiado: texto de antes y de ahora (`None` = no existe).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    /// Archivo.
    pub path: PathBuf,
    /// Texto antes de la sesion.
    pub before: Option<String>,
    /// Texto actual en disco.
    pub after: Option<String>,
}

impl Changes {
    /// Sin cambios.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Si ya se sigue `path`.
    #[must_use]
    pub fn is_tracked(&self, path: &Path) -> bool {
        self.tracked.iter().any(|t| t.path == path)
    }

    /// Empieza a seguir el archivo de `diff` (si no se seguia) guardando como
    /// estaba. Si en disco ya esta el texto nuevo, deduce el anterior del diff.
    pub fn track(&mut self, diff: &FileDiff) {
        if self.is_tracked(&diff.path) {
            return;
        }
        let current = read(&diff.path);
        let before = match (&current, &diff.old_text) {
            // Archivo entero ya escrito: lo anterior es el texto viejo del diff.
            (Some(now), Some(old)) if *now == diff.new_text && *old != diff.new_text => {
                Some(old.clone())
            }
            // Fragmento ya aplicado: se deshace una vez.
            (Some(now), Some(old))
                if !old.is_empty()
                    && !diff.new_text.is_empty()
                    && !now.contains(old.as_str())
                    && now.contains(diff.new_text.as_str()) =>
            {
                Some(now.replacen(diff.new_text.as_str(), old, 1))
            }
            // Archivo nuevo que ya se creo.
            (Some(now), None) if *now == diff.new_text => None,
            _ => current,
        };
        self.tracked.push(Tracked {
            path: diff.path.clone(),
            before,
        });
    }

    /// Archivos cuyo contenido actual difiere del de antes, en el orden en que se
    /// tocaron. Lee el disco.
    #[must_use]
    pub fn list(&self) -> Vec<FileChange> {
        self.tracked
            .iter()
            .filter_map(|t| {
                let after = read(&t.path);
                (after != t.before).then(|| FileChange {
                    path: t.path.clone(),
                    before: t.before.clone(),
                    after,
                })
            })
            .collect()
    }
}

impl FileChange {
    /// Lineas anadidas y quitadas.
    #[must_use]
    pub fn stats(&self) -> (usize, usize) {
        let before = self.before.as_deref().unwrap_or("");
        let after = self.after.as_deref().unwrap_or("");
        let diff = TextDiff::from_lines(before, after);
        diff.iter_all_changes()
            .fold((0, 0), |(added, removed), change| match change.tag() {
                similar::ChangeTag::Insert => (added + 1, removed),
                similar::ChangeTag::Delete => (added, removed + 1),
                similar::ChangeTag::Equal => (added, removed),
            })
    }

    /// Parche unificado con `label` como nombre del archivo.
    #[must_use]
    pub fn unified(&self, label: &str) -> String {
        let before = self.before.as_deref().unwrap_or("");
        let after = self.after.as_deref().unwrap_or("");
        let old = if self.before.is_some() {
            format!("a/{label}")
        } else {
            "/dev/null".to_owned()
        };
        let new = if self.after.is_some() {
            format!("b/{label}")
        } else {
            "/dev/null".to_owned()
        };
        TextDiff::from_lines(before, after)
            .unified_diff()
            .context_radius(3)
            .header(&old, &new)
            .to_string()
    }
}

/// Texto del archivo con saltos `\n`, o `None` si no existe o no se puede leer
/// como texto.
fn read(path: &Path) -> Option<String> {
    Document::open(path).ok().map(|(_, text)| text)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn diff(path: &Path, old: Option<&str>, new: &str) -> FileDiff {
        FileDiff {
            path: path.to_path_buf(),
            old_text: old.map(str::to_owned),
            new_text: new.to_owned(),
        }
    }

    #[test]
    fn guarda_el_antes_y_compara_con_el_disco() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("calc.py");
        fs::write(&file, "a\r\nb\r\n").unwrap();
        let mut changes = Changes::new();
        changes.track(&diff(&file, Some("b"), "c"));
        assert!(changes.list().is_empty(), "sin escribir aun no hay cambios");

        fs::write(&file, "a\r\nc\r\n").unwrap();
        let list = changes.list();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].before.as_deref(), Some("a\nb\n"));
        assert_eq!(list[0].after.as_deref(), Some("a\nc\n"));
        assert_eq!(list[0].stats(), (1, 1));
        let patch = list[0].unified("calc.py");
        assert!(
            patch.starts_with("--- a/calc.py\n+++ b/calc.py\n@@"),
            "{patch}"
        );
        assert!(patch.contains("-b\n+c\n"), "{patch}");
    }

    #[test]
    fn si_llega_tarde_deshace_el_fragmento() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("x.txt");
        fs::write(&file, "uno\nDOS\ntres\n").unwrap();
        let mut changes = Changes::new();
        changes.track(&diff(&file, Some("dos"), "DOS"));
        assert_eq!(
            changes.list()[0].before.as_deref(),
            Some("uno\ndos\ntres\n")
        );
    }

    #[test]
    fn archivo_nuevo_y_borrado() {
        let tmp = tempfile::tempdir().unwrap();
        let nuevo = tmp.path().join("nuevo.txt");
        let viejo = tmp.path().join("viejo.txt");
        fs::write(&viejo, "adios\n").unwrap();
        let mut changes = Changes::new();
        changes.track(&diff(&nuevo, None, "hola\n"));
        changes.track(&diff(&viejo, Some("adios\n"), ""));
        fs::write(&nuevo, "hola\n").unwrap();
        fs::remove_file(&viejo).unwrap();

        let list = changes.list();
        assert_eq!(list.len(), 2);
        assert_eq!(
            (list[0].before.as_deref(), list[0].after.as_deref()),
            (None, Some("hola\n"))
        );
        assert!(
            list[0]
                .unified("nuevo.txt")
                .starts_with("--- /dev/null\n+++ b/nuevo.txt")
        );
        assert_eq!(list[1].after, None);
        assert_eq!(list[1].stats(), (0, 1));
    }

    #[test]
    fn se_sigue_una_sola_vez() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("f.txt");
        fs::write(&file, "1\n").unwrap();
        let mut changes = Changes::new();
        changes.track(&diff(&file, Some("1"), "2"));
        fs::write(&file, "2\n").unwrap();
        // Segunda edicion: no debe mover el "antes".
        changes.track(&diff(&file, Some("2"), "3"));
        fs::write(&file, "3\n").unwrap();
        let list = changes.list();
        assert_eq!(list[0].before.as_deref(), Some("1\n"));
        assert_eq!(list[0].after.as_deref(), Some("3\n"));
    }
}
