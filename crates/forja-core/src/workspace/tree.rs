//! Modelo del arbol de archivos: carga perezosa, filas visibles y seleccion.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use ignore::WalkBuilder;

use super::error::{Error, Result};

/// Tipo de una entrada del arbol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    /// Carpeta (o enlace a una carpeta).
    Dir,
    /// Cualquier otra cosa.
    File,
}

#[derive(Debug, Clone)]
struct Entry {
    path: PathBuf,
    name: String,
    kind: EntryKind,
}

/// Fila visible del arbol, en el orden en que se dibuja.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// Ruta absoluta de la entrada.
    pub path: PathBuf,
    /// Nombre que se muestra.
    pub name: String,
    /// Nivel de sangria: 0 para los hijos directos de la raiz.
    pub depth: usize,
    /// Carpeta o archivo.
    pub kind: EntryKind,
    /// Si es una carpeta abierta.
    pub expanded: bool,
}

/// Arbol de archivos de un repo abierto.
///
/// Cada carpeta se lee solo la primera vez que se abre. Se respetan `.gitignore`,
/// `.git/info/exclude` y el ignore global de git; `.git` nunca se muestra.
#[derive(Debug)]
pub struct FileTree {
    root: PathBuf,
    children: HashMap<PathBuf, Vec<Entry>>,
    expanded: HashSet<PathBuf>,
    rows: Vec<Row>,
    selected: Option<PathBuf>,
}

impl FileTree {
    /// Abre `root` y lee su primer nivel.
    ///
    /// # Errors
    ///
    /// [`Error::NotADirectory`] si `root` no es una carpeta, o [`Error::Io`] si no se
    /// puede leer.
    pub fn open(root: impl Into<PathBuf>) -> Result<Self> {
        let root = root.into();
        if !root.is_dir() {
            return Err(Error::NotADirectory(root));
        }
        let listing = list_dir(&root)?;
        let mut tree = Self {
            root: root.clone(),
            children: HashMap::from([(root, listing)]),
            expanded: HashSet::new(),
            rows: Vec::new(),
            selected: None,
        };
        tree.rebuild();
        Ok(tree)
    }

    /// Carpeta raiz del arbol.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Filas visibles, en orden de dibujo.
    #[must_use]
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// Si la carpeta `path` esta abierta.
    #[must_use]
    pub fn is_expanded(&self, path: &Path) -> bool {
        self.expanded.contains(path)
    }

    /// Abre la carpeta `path`, leyendola si es la primera vez.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] si la carpeta no se puede leer.
    pub fn expand(&mut self, path: &Path) -> Result<()> {
        if !self.children.contains_key(path) {
            let listing = list_dir(path)?;
            self.children.insert(path.to_path_buf(), listing);
        }
        self.expanded.insert(path.to_path_buf());
        self.rebuild();
        Ok(())
    }

    /// Cierra la carpeta `path`. Si la seleccion estaba dentro, pasa a `path`.
    pub fn collapse(&mut self, path: &Path) {
        if !self.expanded.remove(path) {
            return;
        }
        if self
            .selected
            .as_deref()
            .is_some_and(|s| s != path && s.starts_with(path))
        {
            self.selected = Some(path.to_path_buf());
        }
        self.rebuild();
    }

    /// Abre o cierra la carpeta `path`.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] si hay que leer la carpeta y falla.
    pub fn toggle(&mut self, path: &Path) -> Result<()> {
        if self.is_expanded(path) {
            self.collapse(path);
            Ok(())
        } else {
            self.expand(path)
        }
    }

    /// Vuelve a leer la raiz y las carpetas abiertas. Las que ya no existen se cierran.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] si la raiz ya no se puede leer; el arbol queda como estaba.
    pub fn refresh(&mut self) -> Result<()> {
        let root_listing = list_dir(&self.root)?;
        let old_index = self.selected_index();
        let old_expanded = std::mem::take(&mut self.expanded);
        self.children.clear();
        self.children.insert(self.root.clone(), root_listing);

        let mut pending = vec![self.root.clone()];
        while let Some(dir) = pending.pop() {
            let subdirs: Vec<PathBuf> = self.children[&dir]
                .iter()
                .filter(|e| e.kind == EntryKind::Dir && old_expanded.contains(&e.path))
                .map(|e| e.path.clone())
                .collect();
            for sub in subdirs {
                if let Ok(listing) = list_dir(&sub) {
                    self.children.insert(sub.clone(), listing);
                    self.expanded.insert(sub.clone());
                    pending.push(sub);
                }
            }
        }
        self.rebuild();

        if self.selected_index().is_none() {
            self.selected = old_index
                .and_then(|i| self.rows.get(i.min(self.rows.len().saturating_sub(1))))
                .map(|r| r.path.clone());
        }
        Ok(())
    }

    /// Ruta seleccionada, si hay.
    #[must_use]
    pub fn selected(&self) -> Option<&Path> {
        self.selected.as_deref()
    }

    /// Posicion de la seleccion en [`FileTree::rows`], si es visible.
    #[must_use]
    pub fn selected_index(&self) -> Option<usize> {
        let selected = self.selected.as_deref()?;
        self.rows.iter().position(|r| r.path == selected)
    }

    /// Selecciona `path` (no comprueba que sea visible).
    pub fn select(&mut self, path: &Path) {
        self.selected = Some(path.to_path_buf());
    }

    /// Baja la seleccion una fila; sin seleccion, elige la primera.
    pub fn select_next(&mut self) {
        let next = self.selected_index().map_or(0, |i| i + 1);
        if let Some(row) = self.rows.get(next) {
            self.selected = Some(row.path.clone());
        }
    }

    /// Sube la seleccion una fila; sin seleccion, elige la primera.
    pub fn select_prev(&mut self) {
        let prev = self.selected_index().map_or(0, |i| i.saturating_sub(1));
        if let Some(row) = self.rows.get(prev) {
            self.selected = Some(row.path.clone());
        }
    }

    /// Flecha izquierda: cierra la carpeta seleccionada o sube a la carpeta padre.
    pub fn select_left(&mut self) {
        let Some(selected) = self.selected.clone() else {
            return;
        };
        if self.is_expanded(&selected) {
            self.collapse(&selected);
        } else if let Some(parent) = selected.parent()
            && parent != self.root
            && parent.starts_with(&self.root)
        {
            self.selected = Some(parent.to_path_buf());
        }
    }

    /// Flecha derecha: abre la carpeta seleccionada o baja a su primer hijo.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] si hay que leer la carpeta y falla.
    pub fn select_right(&mut self) -> Result<()> {
        let Some(index) = self.selected_index() else {
            return Ok(());
        };
        let row = &self.rows[index];
        if row.kind != EntryKind::Dir {
            return Ok(());
        }
        if row.expanded {
            if let Some(child) = self.rows.get(index + 1).filter(|c| c.depth > row.depth) {
                self.selected = Some(child.path.clone());
            }
            Ok(())
        } else {
            let path = row.path.clone();
            self.expand(&path)
        }
    }

    /// Enter: abre o cierra la carpeta seleccionada, o devuelve el archivo a abrir.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] si hay que leer la carpeta y falla.
    pub fn activate(&mut self) -> Result<Option<PathBuf>> {
        let Some(index) = self.selected_index() else {
            return Ok(None);
        };
        let row = &self.rows[index];
        match row.kind {
            EntryKind::File => Ok(Some(row.path.clone())),
            EntryKind::Dir => {
                let path = row.path.clone();
                self.toggle(&path)?;
                Ok(None)
            }
        }
    }

    fn rebuild(&mut self) {
        let mut rows = Vec::new();
        self.push_rows(&self.root, 0, &mut rows);
        self.rows = rows;
    }

    fn push_rows(&self, dir: &Path, depth: usize, rows: &mut Vec<Row>) {
        let Some(entries) = self.children.get(dir) else {
            return;
        };
        for entry in entries {
            let expanded = entry.kind == EntryKind::Dir && self.expanded.contains(&entry.path);
            rows.push(Row {
                path: entry.path.clone(),
                name: entry.name.clone(),
                depth,
                kind: entry.kind,
                expanded,
            });
            if expanded {
                self.push_rows(&entry.path, depth + 1, rows);
            }
        }
    }
}

/// Lee un nivel de `dir` aplicando las reglas de ignorado de git, ordenado con las
/// carpetas primero y por nombre sin distinguir mayusculas.
fn list_dir(dir: &Path) -> Result<Vec<Entry>> {
    // `ignore` convierte los fallos de lectura en entradas de error; se comprueba antes
    // para poder informar de ellos.
    std::fs::read_dir(dir).map_err(|source| Error::Io {
        path: dir.to_path_buf(),
        source,
    })?;

    let walker = WalkBuilder::new(dir)
        .max_depth(Some(1))
        .hidden(false)
        .parents(true)
        .follow_links(false)
        .filter_entry(|e| e.file_name() != ".git")
        .build();

    let mut entries: Vec<Entry> = walker
        .filter_map(std::result::Result::ok)
        .filter(|e| e.depth() == 1)
        .map(|e| {
            let is_dir = e
                .file_type()
                .is_some_and(|t| t.is_dir() || (t.is_symlink() && e.path().is_dir()));
            Entry {
                name: e.file_name().to_string_lossy().into_owned(),
                path: e.into_path(),
                kind: if is_dir {
                    EntryKind::Dir
                } else {
                    EntryKind::File
                },
            }
        })
        .collect();

    entries.sort_by(|a, b| {
        (a.kind != EntryKind::Dir)
            .cmp(&(b.kind != EntryKind::Dir))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// Repo falso: `.git` vacio para que se apliquen las reglas de git.
    fn repo() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join(".git")).unwrap();
        dir
    }

    fn touch(path: &Path) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, "").unwrap();
    }

    fn names(tree: &FileTree) -> Vec<String> {
        tree.rows()
            .iter()
            .map(|r| format!("{}{}", "  ".repeat(r.depth), r.name))
            .collect()
    }

    #[test]
    fn sorts_dirs_first_case_insensitive() {
        let dir = repo();
        touch(&dir.path().join("b.txt"));
        touch(&dir.path().join("A.txt"));
        touch(&dir.path().join("zeta/x"));
        touch(&dir.path().join("Alpha/x"));
        let tree = FileTree::open(dir.path()).unwrap();
        assert_eq!(names(&tree), ["Alpha", "zeta", "A.txt", "b.txt"]);
        assert_eq!(tree.rows()[0].kind, EntryKind::Dir);
        assert_eq!(tree.rows()[3].kind, EntryKind::File);
    }

    #[test]
    fn hides_git_and_ignored_but_shows_dotfiles() {
        let dir = repo();
        fs::write(dir.path().join(".gitignore"), "target/\n*.log\n").unwrap();
        touch(&dir.path().join("target/debug/x"));
        touch(&dir.path().join("app.log"));
        touch(&dir.path().join(".github/workflows/ci.yml"));
        touch(&dir.path().join("src/main.rs"));
        touch(&dir.path().join("src/debug.log"));
        let mut tree = FileTree::open(dir.path()).unwrap();
        assert_eq!(names(&tree), [".github", "src", ".gitignore"]);

        // Las reglas de la raiz se aplican tambien dentro de subcarpetas.
        tree.expand(&dir.path().join("src")).unwrap();
        assert_eq!(names(&tree), [".github", "src", "  main.rs", ".gitignore"]);
    }

    #[test]
    fn nested_gitignore_applies_to_its_folder() {
        let dir = repo();
        fs::create_dir(dir.path().join("web")).unwrap();
        fs::write(dir.path().join("web/.gitignore"), "dist\n").unwrap();
        touch(&dir.path().join("web/dist/app.js"));
        touch(&dir.path().join("web/index.html"));
        touch(&dir.path().join("dist/keep"));
        let mut tree = FileTree::open(dir.path()).unwrap();
        tree.expand(&dir.path().join("web")).unwrap();
        assert_eq!(
            names(&tree),
            ["dist", "web", "  .gitignore", "  index.html"]
        );
    }

    #[test]
    fn reads_folders_only_when_expanded() {
        let dir = repo();
        touch(&dir.path().join("src/a.rs"));
        let mut tree = FileTree::open(dir.path()).unwrap();
        // Creado despues de abrir el arbol: aparece porque `src` aun no se habia leido.
        touch(&dir.path().join("src/b.rs"));
        tree.expand(&dir.path().join("src")).unwrap();
        assert_eq!(names(&tree), ["src", "  a.rs", "  b.rs"]);
        assert!(tree.rows()[0].expanded);
    }

    #[test]
    fn collapse_hides_children_and_keeps_cache() {
        let dir = repo();
        touch(&dir.path().join("src/net/http.rs"));
        let src = dir.path().join("src");
        let net = src.join("net");
        let mut tree = FileTree::open(dir.path()).unwrap();
        tree.expand(&src).unwrap();
        tree.expand(&net).unwrap();
        assert_eq!(names(&tree), ["src", "  net", "    http.rs"]);
        tree.select(&net.join("http.rs"));

        tree.collapse(&src);
        assert_eq!(names(&tree), ["src"]);
        assert_eq!(tree.selected(), Some(src.as_path()));

        // `net` sigue abierta por dentro: al reabrir `src` se ve igual que antes.
        tree.toggle(&src).unwrap();
        assert_eq!(names(&tree), ["src", "  net", "    http.rs"]);
    }

    #[test]
    fn refresh_picks_up_changes_and_drops_missing_folders() {
        let dir = repo();
        touch(&dir.path().join("src/a.rs"));
        touch(&dir.path().join("old/x"));
        let mut tree = FileTree::open(dir.path()).unwrap();
        tree.expand(&dir.path().join("src")).unwrap();
        tree.expand(&dir.path().join("old")).unwrap();
        tree.select(&dir.path().join("old/x"));

        touch(&dir.path().join("src/b.rs"));
        fs::remove_dir_all(dir.path().join("old")).unwrap();
        tree.refresh().unwrap();
        assert_eq!(names(&tree), ["src", "  a.rs", "  b.rs"]);
        assert!(!tree.is_expanded(&dir.path().join("old")));
        // La seleccion desaparecida pasa a una fila cercana.
        assert!(tree.selected_index().is_some());
    }

    #[test]
    fn keyboard_navigation() {
        let dir = repo();
        touch(&dir.path().join("src/main.rs"));
        touch(&dir.path().join("README.md"));
        let src = dir.path().join("src");
        let main = src.join("main.rs");
        let mut tree = FileTree::open(dir.path()).unwrap();

        tree.select_next();
        assert_eq!(tree.selected(), Some(src.as_path()));
        tree.select_right().unwrap(); // abre src
        assert!(tree.is_expanded(&src));
        tree.select_right().unwrap(); // baja al primer hijo
        assert_eq!(tree.selected(), Some(main.as_path()));
        assert_eq!(tree.activate().unwrap(), Some(main.clone()));
        tree.select_left(); // sube al padre
        assert_eq!(tree.selected(), Some(src.as_path()));
        tree.select_left(); // cierra src
        assert!(!tree.is_expanded(&src));
        tree.select_left(); // en la raiz no hace nada
        assert_eq!(tree.selected(), Some(src.as_path()));
        tree.select_next();
        tree.select_next(); // no pasa de la ultima fila
        assert_eq!(
            tree.selected(),
            Some(dir.path().join("README.md").as_path())
        );
        tree.select_prev();
        assert_eq!(tree.activate().unwrap(), None); // Enter en carpeta la abre
        assert!(tree.is_expanded(&src));
    }

    #[test]
    fn errors() {
        let dir = repo();
        touch(&dir.path().join("file.txt"));
        touch(&dir.path().join("gone/x"));
        assert!(matches!(
            FileTree::open(dir.path().join("file.txt")),
            Err(Error::NotADirectory(_))
        ));
        let mut tree = FileTree::open(dir.path()).unwrap();
        fs::remove_dir_all(dir.path().join("gone")).unwrap();
        let err = tree.expand(&dir.path().join("gone")).unwrap_err();
        assert!(matches!(err, Error::Io { .. }));
        assert!(!tree.is_expanded(&dir.path().join("gone")));
    }
}
