//! Vista del arbol de archivos: lista virtualizada sobre [`FileTree`].
//!
//! Solo se crean elementos para las filas que caben en pantalla, asi que un repo con
//! decenas de miles de entradas abiertas cuesta lo mismo que uno pequeno.

use std::ops::Range;
use std::path::PathBuf;

use forja_core::workspace::{self, EntryKind, FileTree, Row};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _};
use gpui_kit::{
    App, Context, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement,
    KeyBinding, ParentElement, Render, ScrollStrategy, SharedString,
    StatefulInteractiveElement as _, Styled, UniformListScrollHandle, Window, actions, div, px,
    uniform_list,
};

actions!(
    arbol,
    [
        /// Baja la seleccion una fila.
        SelectNext,
        /// Sube la seleccion una fila.
        SelectPrev,
        /// Cierra la carpeta o sube a la carpeta padre.
        SelectLeft,
        /// Abre la carpeta o baja a su primer hijo.
        SelectRight,
        /// Abre el archivo o abre y cierra la carpeta.
        Activate,
        /// Vuelve a leer el disco.
        Refresh,
    ]
);

/// Contexto de teclado de la vista.
const KEY_CONTEXT: &str = "FileTree";

/// Alto fijo de cada fila; la lista virtualizada lo necesita uniforme.
const ROW_HEIGHT: f32 = 22.;
/// Sangria por nivel.
const INDENT: f32 = 12.;

/// Registra los atajos del arbol.
pub(crate) fn bind_keys(cx: &mut App) {
    cx.bind_keys(key_bindings());
}

pub(crate) fn key_bindings() -> [KeyBinding; 6] {
    [
        KeyBinding::new("down", SelectNext, Some(KEY_CONTEXT)),
        KeyBinding::new("up", SelectPrev, Some(KEY_CONTEXT)),
        KeyBinding::new("left", SelectLeft, Some(KEY_CONTEXT)),
        KeyBinding::new("right", SelectRight, Some(KEY_CONTEXT)),
        KeyBinding::new("enter", Activate, Some(KEY_CONTEXT)),
        KeyBinding::new("f5", Refresh, Some(KEY_CONTEXT)),
    ]
}

/// Lo que el arbol comunica a quien lo contiene.
pub(crate) enum TreeEvent {
    /// El usuario eligio un archivo para abrirlo.
    Open(PathBuf),
    /// Fallo una lectura del disco; el mensaje es para mostrarlo tal cual.
    Error(String),
}

/// Vista del arbol de archivos.
pub(crate) struct TreeView {
    tree: FileTree,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
}

impl EventEmitter<TreeEvent> for TreeView {}

impl Focusable for TreeView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TreeView {
    pub(crate) fn new(tree: FileTree, cx: &mut Context<Self>) -> Self {
        Self {
            tree,
            focus: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
        }
    }

    /// Tras mover la seleccion: la mantiene visible y redibuja.
    fn reveal(&mut self, cx: &mut Context<Self>) {
        if let Some(index) = self.tree.selected_index() {
            self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
        }
        cx.notify();
    }

    fn report(result: workspace::Result<()>, cx: &mut Context<Self>) {
        if let Err(e) = result {
            cx.emit(TreeEvent::Error(e.to_string()));
        }
    }

    fn select_next(&mut self, _: &SelectNext, _: &mut Window, cx: &mut Context<Self>) {
        self.tree.select_next();
        self.reveal(cx);
    }

    fn select_prev(&mut self, _: &SelectPrev, _: &mut Window, cx: &mut Context<Self>) {
        self.tree.select_prev();
        self.reveal(cx);
    }

    fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.tree.select_left();
        self.reveal(cx);
    }

    fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) {
        let result = self.tree.select_right();
        Self::report(result, cx);
        self.reveal(cx);
    }

    fn activate(&mut self, _: &Activate, _: &mut Window, cx: &mut Context<Self>) {
        match self.tree.activate() {
            Ok(Some(file)) => cx.emit(TreeEvent::Open(file)),
            Ok(None) => {}
            Err(e) => cx.emit(TreeEvent::Error(e.to_string())),
        }
        self.reveal(cx);
    }

    fn refresh(&mut self, _: &Refresh, _: &mut Window, cx: &mut Context<Self>) {
        let result = self.tree.refresh();
        Self::report(result, cx);
        self.reveal(cx);
    }

    /// Clic en una fila: la selecciona; si es carpeta la abre o cierra, si es
    /// archivo pide abrirlo.
    fn click(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        let Some(row) = self.tree.rows().get(index).cloned() else {
            return;
        };
        self.tree.select(&row.path);
        match row.kind {
            EntryKind::Dir => {
                let result = self.tree.toggle(&row.path);
                Self::report(result, cx);
            }
            EntryKind::File => cx.emit(TreeEvent::Open(row.path)),
        }
        cx.notify();
    }

    fn render_rows(
        &mut self,
        range: Range<usize>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<impl IntoElement + use<>> {
        let selected = self.tree.selected_index();
        let theme = cx.theme();
        let (active, hover, muted) = (theme.list_active, theme.list_hover, theme.muted_foreground);

        let rows = self.tree.rows();
        range
            .filter_map(|index| rows.get(index).map(|row| (index, row)))
            .map(|(index, row)| {
                let (chevron, icon) = row_icons(row);
                div()
                    .id(index)
                    .h(px(ROW_HEIGHT))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .pl(px(indent(row.depth)))
                    .pr(px(8.))
                    .cursor_pointer()
                    .when_selected(selected == Some(index), active)
                    .hover(move |s| s.bg(hover))
                    .child(
                        div()
                            .w(px(12.))
                            .flex_none()
                            .text_color(muted)
                            .children(chevron.map(|c| Icon::new(c).xsmall())),
                    )
                    .child(Icon::new(icon).small().text_color(muted))
                    .child(
                        div()
                            .flex_1()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(SharedString::from(row.name.clone())),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.click(index, window, cx);
                    }))
            })
            .collect()
    }
}

/// Icono de despliegue (solo carpetas) e icono de la entrada.
fn row_icons(row: &Row) -> (Option<IconName>, IconName) {
    match (row.kind, row.expanded) {
        (EntryKind::Dir, true) => (Some(IconName::ChevronDown), IconName::FolderOpen),
        (EntryKind::Dir, false) => (Some(IconName::ChevronRight), IconName::Folder),
        (EntryKind::File, _) => (None, IconName::File),
    }
}

/// Sangria en pixeles para un nivel de profundidad.
#[allow(clippy::cast_precision_loss)] // la profundidad de un arbol real cabe de sobra en f32
fn indent(depth: usize) -> f32 {
    8. + INDENT * depth as f32
}

/// Fondo de la fila seleccionada.
trait WhenSelected: Styled + Sized {
    fn when_selected(self, selected: bool, color: gpui_kit::Hsla) -> Self {
        if selected { self.bg(color) } else { self }
    }
}

impl<T: Styled> WhenSelected for T {}

impl Render for TreeView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.tree.rows().len();
        let content = if count == 0 {
            div()
                .p(px(8.))
                .text_color(cx.theme().muted_foreground)
                .child("(carpeta vacia)")
                .into_any_element()
        } else {
            uniform_list("arbol-filas", count, cx.processor(Self::render_rows))
                .track_scroll(&self.scroll)
                .size_full()
                .into_any_element()
        };

        div()
            .id("arbol")
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::select_next))
            .on_action(cx.listener(Self::select_prev))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::activate))
            .on_action(cx.listener(Self::refresh))
            .size_full()
            .py(px(4.))
            .child(content)
    }
}
