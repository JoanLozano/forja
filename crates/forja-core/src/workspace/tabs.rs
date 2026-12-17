//! Lista de pestanas abiertas, generica sobre lo que la UI guarda en cada una.

use std::path::{Path, PathBuf};

/// Una pestana: un archivo y lo que la UI necesite para mostrarlo (`T`).
#[derive(Debug)]
pub struct Tab<T> {
    /// Archivo de la pestana.
    pub path: PathBuf,
    /// Si tiene cambios sin guardar.
    pub dirty: bool,
    /// Datos de la UI (por ejemplo, el estado del editor).
    pub data: T,
}

/// Pestanas abiertas y cual esta activa.
#[derive(Debug)]
pub struct Tabs<T> {
    items: Vec<Tab<T>>,
    active: Option<usize>,
}

impl<T> Default for Tabs<T> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            active: None,
        }
    }
}

impl<T> Tabs<T> {
    /// Lista vacia.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Numero de pestanas.
    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Si no hay pestanas.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Pestanas en orden.
    pub fn iter(&self) -> impl Iterator<Item = &Tab<T>> {
        self.items.iter()
    }

    /// Pestana en la posicion `index`.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<&Tab<T>> {
        self.items.get(index)
    }

    /// Pestana en la posicion `index`, mutable.
    pub fn get_mut(&mut self, index: usize) -> Option<&mut Tab<T>> {
        self.items.get_mut(index)
    }

    /// Posicion de la pestana de `path`, si esta abierta.
    #[must_use]
    pub fn position(&self, path: &Path) -> Option<usize> {
        self.items.iter().position(|t| t.path == path)
    }

    /// Posicion de la pestana activa.
    #[must_use]
    pub fn active_index(&self) -> Option<usize> {
        self.active
    }

    /// Pestana activa.
    #[must_use]
    pub fn active(&self) -> Option<&Tab<T>> {
        self.active.and_then(|i| self.items.get(i))
    }

    /// Abre `path` y la activa. Si ya estaba abierta solo la activa; si no, crea
    /// sus datos con `make` y la pone a la derecha de la activa.
    ///
    /// # Errors
    ///
    /// Lo que devuelva `make`; en ese caso no se abre nada.
    pub fn open<E>(
        &mut self,
        path: &Path,
        make: impl FnOnce() -> Result<T, E>,
    ) -> Result<usize, E> {
        if let Some(index) = self.position(path) {
            self.active = Some(index);
            return Ok(index);
        }
        let data = make()?;
        let index = self.active.map_or(self.items.len(), |i| i + 1);
        self.items.insert(
            index,
            Tab {
                path: path.to_path_buf(),
                dirty: false,
                data,
            },
        );
        self.active = Some(index);
        Ok(index)
    }

    /// Activa la pestana `index` si existe.
    pub fn activate(&mut self, index: usize) {
        if index < self.items.len() {
            self.active = Some(index);
        }
    }

    /// Activa la siguiente, volviendo al principio tras la ultima.
    pub fn activate_next(&mut self) {
        if let Some(i) = self.active {
            self.active = Some((i + 1) % self.items.len());
        }
    }

    /// Activa la anterior, volviendo al final antes de la primera.
    pub fn activate_prev(&mut self) {
        if let Some(i) = self.active {
            let len = self.items.len();
            self.active = Some((i + len - 1) % len);
        }
    }

    /// Cierra la pestana `index` y la devuelve. Si era la activa, pasa a la de su
    /// derecha, o a la de su izquierda si era la ultima.
    pub fn close(&mut self, index: usize) -> Option<Tab<T>> {
        if index >= self.items.len() {
            return None;
        }
        let tab = self.items.remove(index);
        self.active = match self.active {
            _ if self.items.is_empty() => None,
            Some(a) if a > index => Some(a - 1),
            Some(a) if a == index => Some(index.min(self.items.len() - 1)),
            other => other,
        };
        Some(tab)
    }

    /// Posiciones de las pestanas con cambios sin guardar.
    #[must_use]
    pub fn dirty(&self) -> Vec<usize> {
        self.items
            .iter()
            .enumerate()
            .filter(|(_, t)| t.dirty)
            .map(|(i, _)| i)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(tabs: &mut Tabs<u32>, name: &str, data: u32) -> usize {
        tabs.open(Path::new(name), || Ok::<_, ()>(data)).unwrap()
    }

    fn names(tabs: &Tabs<u32>) -> Vec<String> {
        tabs.iter().map(|t| t.path.display().to_string()).collect()
    }

    #[test]
    fn opens_next_to_active_and_reuses_existing() {
        let mut tabs = Tabs::new();
        open(&mut tabs, "a", 1);
        open(&mut tabs, "b", 2);
        tabs.activate(0);
        open(&mut tabs, "c", 3);
        assert_eq!(names(&tabs), ["a", "c", "b"]);
        assert_eq!(tabs.active_index(), Some(1));

        // Ya abierta: no crea otra ni llama a `make`.
        let index = tabs
            .open(Path::new("b"), || -> Result<u32, ()> {
                panic!("no debe crear")
            })
            .unwrap();
        assert_eq!(index, 2);
        assert_eq!(tabs.len(), 3);
        assert_eq!(tabs.active().unwrap().data, 2);
    }

    #[test]
    fn failed_open_changes_nothing() {
        let mut tabs = Tabs::new();
        open(&mut tabs, "a", 1);
        let err = tabs.open(Path::new("b"), || Err("binario"));
        assert_eq!(err, Err("binario"));
        assert_eq!(names(&tabs), ["a"]);
        assert_eq!(tabs.active_index(), Some(0));
    }

    #[test]
    fn next_and_prev_wrap_around() {
        let mut tabs = Tabs::new();
        for (i, n) in ["a", "b", "c"].into_iter().enumerate() {
            open(&mut tabs, n, u32::try_from(i).unwrap());
        }
        assert_eq!(tabs.active_index(), Some(2));
        tabs.activate_next();
        assert_eq!(tabs.active_index(), Some(0));
        tabs.activate_prev();
        assert_eq!(tabs.active_index(), Some(2));
    }

    #[test]
    fn closing_moves_active_to_a_neighbour() {
        let mut tabs = Tabs::new();
        for (i, n) in ["a", "b", "c", "d"].into_iter().enumerate() {
            open(&mut tabs, n, u32::try_from(i).unwrap());
        }
        tabs.activate(1);
        assert_eq!(tabs.close(1).unwrap().path, Path::new("b"));
        assert_eq!(tabs.active().unwrap().path, Path::new("c")); // la de la derecha

        tabs.close(0); // cerrar una anterior desplaza el indice activo
        assert_eq!(tabs.active().unwrap().path, Path::new("c"));

        tabs.activate(1);
        tabs.close(1); // era la ultima: pasa a la izquierda
        assert_eq!(tabs.active().unwrap().path, Path::new("c"));

        tabs.close(0);
        assert!(tabs.is_empty());
        assert_eq!(tabs.active_index(), None);
        assert!(tabs.close(0).is_none());
        tabs.activate_next(); // sin pestanas no hace nada
    }

    #[test]
    fn tracks_dirty_tabs() {
        let mut tabs = Tabs::new();
        open(&mut tabs, "a", 1);
        open(&mut tabs, "b", 2);
        tabs.get_mut(1).unwrap().dirty = true;
        assert_eq!(tabs.dirty(), [1]);
    }
}
