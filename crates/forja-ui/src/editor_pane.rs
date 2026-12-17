//! Area de edicion: barra de pestanas y el editor de `gpui-kit` de la activa.
//!
//! Cada pestana conserva su propio estado de editor (cursor, scroll, deshacer).

use std::path::{Path, PathBuf};

use forja_core::workspace::{Document, Tabs};
use gpui_kit::component::input::{Editor, EditorState, InputEvent};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _};
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement, Render, SharedString, Styled, Subscription, Window, div, px,
};

/// Lo que el area de edicion comunica a la ventana.
pub(crate) enum PaneEvent {
    /// Mensaje informativo para la barra de estado.
    Status(String),
    /// Error para la barra de estado.
    Error(String),
}

/// Datos de la UI para una pestana.
pub(crate) struct OpenFile {
    pub(crate) doc: Document,
    pub(crate) editor: Entity<EditorState>,
    _changes: Subscription,
}

/// Barra de pestanas y editor activo.
pub(crate) struct EditorPane {
    tabs: Tabs<OpenFile>,
}

impl EventEmitter<PaneEvent> for EditorPane {}

impl EditorPane {
    pub(crate) fn new() -> Self {
        Self { tabs: Tabs::new() }
    }

    /// Abre `path` en una pestana (o activa la que ya lo tenia) y le da el foco.
    pub(crate) fn open(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let result = self.tabs.open(path, || {
            let (doc, text) = Document::open(path)?;
            let editor = cx.new(|cx| {
                let mut state = EditorState::new(window, cx).soft_wrap(false);
                state.set_value(text, window, cx);
                state
            });
            let changes = cx.subscribe(&editor, {
                let path = path.to_path_buf();
                move |this: &mut Self, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.mark_dirty(&path, cx);
                    }
                }
            });
            Ok::<_, forja_core::workspace::Error>(OpenFile {
                doc,
                editor,
                _changes: changes,
            })
        });
        match result {
            Ok(_) => {
                self.focus_active(window, cx);
                self.emit_active_status(cx);
            }
            Err(e) => cx.emit(PaneEvent::Error(e.to_string())),
        }
        cx.notify();
    }

    fn mark_dirty(&mut self, path: &Path, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.position(path).and_then(|i| self.tabs.get_mut(i))
            && !tab.dirty
        {
            tab.dirty = true;
            cx.notify();
        }
    }

    fn activate(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.tabs.activate(index);
        self.focus_active(window, cx);
        self.emit_active_status(cx);
        cx.notify();
    }

    /// Cierra la pestana `index` sin preguntar.
    fn close_now(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.tabs.close(index);
        self.focus_active(window, cx);
        self.emit_active_status(cx);
        cx.notify();
    }

    fn focus_active(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.active() {
            tab.data
                .editor
                .update(cx, |state, cx| state.focus(window, cx));
        }
    }

    fn emit_active_status(&self, cx: &mut Context<Self>) {
        let status = self.tabs.active().map_or_else(String::new, |tab| {
            format!(
                "{}  ·  {}",
                tab.path.display(),
                tab.data.doc.line_ending().label()
            )
        });
        cx.emit(PaneEvent::Status(status));
    }

    fn render_tab_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let tabs = self.tabs.iter().enumerate().map(|(index, tab)| {
            let name = tab.data.doc.name();
            let label = if tab.dirty {
                format!("● {name}")
            } else {
                name
            };
            let close = div()
                .id(("cerrar", index))
                .ml(px(4.))
                .rounded(px(3.))
                .text_color(muted)
                .child(Icon::new(IconName::Close).xsmall())
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.close_now(index, window, cx);
                    }),
                );
            Tab::new().label(SharedString::from(label)).suffix(close)
        });
        TabBar::new("pestanas")
            .children(tabs)
            .selected_index(self.tabs.active_index().unwrap_or(0))
            .on_click(cx.listener(|this, index: &usize, window, cx| {
                this.activate(*index, window, cx);
            }))
    }

    /// Ruta de la pestana activa.
    #[allow(dead_code)] // la usa la ventana a partir del guardado
    pub(crate) fn active_path(&self) -> Option<PathBuf> {
        self.tabs.active().map(|t| t.path.clone())
    }
}

impl Render for EditorPane {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(tab) = self.tabs.active() else {
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(cx.theme().muted_foreground)
                .child("Elige un archivo en el arbol para abrirlo")
                .into_any_element();
        };
        let editor = tab.data.editor.clone();
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(self.render_tab_bar(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(Editor::new(&editor).h_full()),
            )
            .into_any_element()
    }
}
