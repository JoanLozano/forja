//! Area de edicion: barra de pestanas y el editor de `gpui-kit` de la activa.
//!
//! Cada pestana conserva su propio estado de editor (cursor, scroll, deshacer).

use std::path::{Path, PathBuf};

use forja_core::workspace::{Document, Error, Language, Tabs};
use gpui_kit::component::input::{Editor, EditorState, InputEvent};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _};
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement, PromptLevel, Render, SharedString, Styled, Subscription, Window,
    div, px,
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
    /// Lenguaje detectado al abrir; `None` es texto plano.
    pub(crate) language: Option<Language>,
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
            let language = Language::from_path(path);
            let editor = cx.new(|cx| {
                let mut state = EditorState::new(window, cx)
                    .soft_wrap(false)
                    .language(language.map_or("text", Language::id));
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
                language,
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

    /// Vuelve a leer las pestanas cuyo archivo cambio en disco (por ejemplo, porque
    /// lo edito el agente). Las que tienen cambios sin guardar no se tocan: se avisa
    /// y, al guardar, se pregunta antes de sobrescribir.
    pub(crate) fn reload_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut kept = Vec::new();
        let mut reloaded = Vec::new();
        for index in 0..self.tabs.len() {
            let Some(tab) = self.tabs.get(index) else {
                continue;
            };
            if !tab.path.exists() || !tab.data.doc.changed_on_disk() {
                continue;
            }
            if tab.dirty {
                kept.push(tab.data.doc.name());
                continue;
            }
            match Document::open(&tab.path) {
                Ok((doc, text)) => {
                    let editor = tab.data.editor.clone();
                    editor.update(cx, |editor, cx| editor.set_value(text, window, cx));
                    if let Some(tab) = self.tabs.get_mut(index) {
                        reloaded.push(tab.data.doc.name());
                        tab.data.doc = doc;
                    }
                }
                Err(e) => cx.emit(PaneEvent::Error(e.to_string())),
            }
        }
        if !kept.is_empty() {
            cx.emit(PaneEvent::Error(format!(
                "Cambiado en disco con cambios sin guardar (no se recargo): {}",
                kept.join(", ")
            )));
        } else if !reloaded.is_empty() {
            cx.emit(PaneEvent::Status(format!(
                "Recargado del disco: {}",
                reloaded.join(", ")
            )));
        }
        if !reloaded.is_empty() {
            cx.notify();
        }
    }

    /// Numero de pestanas con cambios sin guardar.
    pub(crate) fn dirty_count(&self) -> usize {
        self.tabs.dirty().len()
    }

    /// Guarda la pestana activa.
    pub(crate) fn save_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = self.tabs.active_index() {
            self.save(index, false, window, cx);
        }
    }

    /// Guarda todas las pestanas con cambios. Devuelve si todas quedaron guardadas.
    pub(crate) fn save_all(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let mut all = true;
        for index in self.tabs.dirty() {
            all &= self.save(index, false, window, cx);
        }
        all
    }

    /// Guarda la pestana `index`. Si el archivo cambio en disco pregunta antes de
    /// sobrescribirlo y devuelve `false`; la respuesta llega despues.
    fn save(
        &mut self,
        index: usize,
        force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(editor) = self.tabs.get(index).map(|t| t.data.editor.clone()) else {
            return false;
        };
        let text = editor.read(cx).value().to_string();
        let Some(tab) = self.tabs.get_mut(index) else {
            return false;
        };
        match tab.data.doc.save(&text, force) {
            Ok(()) => {
                tab.dirty = false;
                let message = format!("Guardado {}", tab.path.display());
                cx.emit(PaneEvent::Status(message));
                cx.notify();
                true
            }
            Err(Error::ChangedOnDisk(path)) => {
                Self::confirm_overwrite(path, window, cx);
                false
            }
            Err(e) => {
                cx.emit(PaneEvent::Error(e.to_string()));
                false
            }
        }
    }

    fn confirm_overwrite(path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let message = format!(
            "{} cambio en disco desde que lo abriste.",
            path.file_name().unwrap_or_default().to_string_lossy()
        );
        let answer = window.prompt(
            PromptLevel::Warning,
            &message,
            Some("Si lo sobrescribes, se pierden los cambios hechos fuera de Forja."),
            &["Sobrescribir", "Cancelar"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Ok(0) {
                this.update_in(cx, |this, window, cx| {
                    if let Some(index) = this.tabs.position(&path) {
                        this.save(index, true, window, cx);
                    }
                })
                .ok();
            }
        })
        .detach();
    }

    /// Cierra la pestana activa, preguntando si tiene cambios.
    pub(crate) fn close_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = self.tabs.active_index() {
            self.request_close(index, window, cx);
        }
    }

    /// Cierra la pestana `index`; si tiene cambios pregunta si guardarlos.
    fn request_close(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(index) else {
            return;
        };
        if !tab.dirty {
            self.close_now(index, window, cx);
            return;
        }
        let path = tab.path.clone();
        let message = format!("¿Guardar los cambios de {}?", tab.data.doc.name());
        let answer = window.prompt(
            PromptLevel::Warning,
            &message,
            Some("Si no los guardas, se pierden."),
            &["Guardar", "Descartar", "Cancelar"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let Ok(choice) = answer.await else { return };
            this.update_in(cx, |this, window, cx| {
                let Some(index) = this.tabs.position(&path) else {
                    return;
                };
                let close = match choice {
                    0 => this.save(index, false, window, cx),
                    1 => true,
                    _ => false,
                };
                if close {
                    this.close_now(index, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Pasa a la pestana siguiente.
    pub(crate) fn next_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tabs.activate_next();
        self.after_switch(window, cx);
    }

    /// Pasa a la pestana anterior.
    pub(crate) fn prev_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tabs.activate_prev();
        self.after_switch(window, cx);
    }

    fn after_switch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
                "{}  ·  {}  ·  {}",
                tab.path.display(),
                tab.data.language.map_or("Texto", Language::display_name),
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
                        this.request_close(index, window, cx);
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
