//! Pestana "Cambios" del panel del agente: archivos que el agente cambio en la
//! sesion y el diff del elegido. Un clic en "Abrir" lo abre en el editor.

use std::path::{Path, PathBuf};

use forja_core::agent::FileChange;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::diff::{Diff, DiffFile, DiffState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, InteractiveElement as _, IntoElement,
    ParentElement, Render, StatefulInteractiveElement as _, Styled, Window, div, px,
};

/// Lo que pide la vista de cambios.
pub(crate) enum ChangesEvent {
    /// Abrir este archivo en el editor.
    Open(PathBuf),
}

pub(crate) struct ChangesView {
    root: PathBuf,
    list: Vec<FileChange>,
    /// Archivo cuyo diff se muestra.
    selected: Option<PathBuf>,
    diff: Entity<DiffState>,
}

impl EventEmitter<ChangesEvent> for ChangesView {}

impl ChangesView {
    pub(crate) fn new(root: PathBuf, cx: &mut Context<Self>) -> Self {
        Self {
            root,
            list: Vec::new(),
            selected: None,
            diff: cx.new(|cx| DiffState::new(Vec::new(), cx)),
        }
    }

    /// Numero de archivos cambiados.
    pub(crate) fn len(&self) -> usize {
        self.list.len()
    }

    /// Nueva lista de cambios (tras una herramienta o un turno).
    pub(crate) fn set_list(&mut self, list: Vec<FileChange>, cx: &mut Context<Self>) {
        self.list = list;
        let keep = self
            .selected
            .as_ref()
            .is_some_and(|path| self.list.iter().any(|c| &c.path == path));
        if !keep {
            self.selected = self.list.first().map(|c| c.path.clone());
        }
        self.refresh_diff(cx);
        cx.notify();
    }

    fn select(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.selected = Some(path);
        self.refresh_diff(cx);
        cx.notify();
    }

    fn refresh_diff(&mut self, cx: &mut Context<Self>) {
        let files = self
            .selected
            .as_ref()
            .and_then(|path| self.list.iter().find(|c| &c.path == path))
            .map(|change| DiffFile::parse(&change.unified(&self.relative(&change.path))))
            .and_then(Result::ok)
            .unwrap_or_default();
        self.diff.update(cx, |diff, cx| diff.set_files(files, cx));
    }

    /// Ruta relativa al repo, con `/`.
    fn relative(&self, path: &Path) -> String {
        path.strip_prefix(&self.root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/")
    }
}

impl Render for ChangesView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        if self.list.is_empty() {
            return div()
                .p(px(10.))
                .text_color(theme.muted_foreground)
                .child("El agente aun no ha cambiado archivos en esta sesion.")
                .into_any_element();
        }
        let rows = self.list.iter().enumerate().map(|(i, change)| {
            let (added, removed) = change.stats();
            let selected = self.selected.as_ref() == Some(&change.path);
            let path = change.path.clone();
            let open = change.path.clone();
            let state = match (&change.before, &change.after) {
                (None, _) => " (nuevo)",
                (_, None) => " (borrado)",
                _ => "",
            };
            div()
                .id(("cambio", i))
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(10.))
                .py(px(4.))
                .cursor_pointer()
                .when(selected, |row| row.bg(theme.list_active))
                .hover(|row| row.bg(theme.list_hover))
                .on_click(cx.listener(move |this, _, _, cx| this.select(path.clone(), cx)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(format!("{}{state}", self.relative(&change.path))),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.success)
                        .child(format!("+{added}")),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.danger)
                        .child(format!("-{removed}")),
                )
                .child(
                    Button::new(("abrir", i))
                        .ghost()
                        .xsmall()
                        .label("Abrir")
                        .disabled(change.after.is_none())
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(ChangesEvent::Open(open.clone()));
                        })),
                )
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .py(px(4.))
                    .border_b_1()
                    .border_color(theme.border)
                    .children(rows),
            )
            .child(div().flex_1().min_h_0().child(Diff::new(&self.diff)))
            .into_any_element()
    }
}
