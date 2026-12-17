//! Ventana principal: panel lateral, area de trabajo y barra de estado.

use std::path::PathBuf;

use forja_core::workspace::{self, FileTree};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AppContext, Bounds, Context, Entity, Focusable as _, IntoElement, ParentElement, Render,
    SharedString, Styled, Subscription, TaskExt, TitlebarOptions, Window, WindowBounds,
    WindowOptions, div, px, size,
};

use crate::editor_pane::{EditorPane, PaneEvent};
use crate::tree_view::{self, TreeEvent, TreeView};

/// Abre la ventana principal sobre la carpeta `root` y bloquea hasta cerrarla.
///
/// # Errors
///
/// Si `root` no es una carpeta legible; en ese caso no se abre ninguna ventana.
pub fn run(root: PathBuf) -> workspace::Result<()> {
    let tree = FileTree::open(root)?;
    let title = window_title(&tree);

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            tree_view::bind_keys(cx);
            let bounds = Bounds::centered(None, size(px(1200.), px(800.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some(title.into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| Workbench::new(tree, window, cx))
            })
            .detach_and_log_err(cx);
        });
    Ok(())
}

fn window_title(tree: &FileTree) -> String {
    let name = tree.root().file_name().map_or_else(
        || tree.root().display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    format!("{name} - Forja")
}

/// Contenido de la ventana principal.
struct Workbench {
    tree: Entity<TreeView>,
    pane: Entity<EditorPane>,
    status: SharedString,
    status_is_error: bool,
    _subscriptions: [Subscription; 2],
}

impl Workbench {
    fn new(tree: FileTree, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let status = tree.root().display().to_string().into();
        let tree = cx.new(|cx| TreeView::new(tree, cx));
        let pane = cx.new(|_| EditorPane::new());

        let tree_events = cx.subscribe_in(
            &tree,
            window,
            |this, _tree, event: &TreeEvent, window, cx| match event {
                TreeEvent::Open(path) => {
                    this.pane.update(cx, |pane, cx| pane.open(path, window, cx));
                }
                TreeEvent::Error(message) => this.set_status(message.clone(), true, cx),
            },
        );
        let pane_events = cx.subscribe(&pane, |this, _pane, event: &PaneEvent, cx| match event {
            PaneEvent::Status(message) => this.set_status(message.clone(), false, cx),
            PaneEvent::Error(message) => this.set_status(message.clone(), true, cx),
        });

        tree.focus_handle(cx).focus(window, cx);
        Self {
            tree,
            pane,
            status,
            status_is_error: false,
            _subscriptions: [tree_events, pane_events],
        }
    }

    fn set_status(&mut self, message: String, is_error: bool, cx: &mut Context<Self>) {
        self.status = message.into();
        self.status_is_error = is_error;
        cx.notify();
    }
}

impl Render for Workbench {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let status_color = if self.status_is_error {
            theme.danger
        } else {
            theme.muted_foreground
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.background)
            .text_color(theme.foreground)
            .text_sm()
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_row()
                    .child(
                        div()
                            .w(px(280.))
                            .h_full()
                            .flex_none()
                            .bg(theme.sidebar)
                            .border_r_1()
                            .border_color(theme.sidebar_border)
                            .child(self.tree.clone()),
                    )
                    .child(div().flex_1().min_w_0().h_full().child(self.pane.clone())),
            )
            .child(
                div()
                    .px(px(8.))
                    .py(px(2.))
                    .bg(theme.status_bar)
                    .border_t_1()
                    .border_color(theme.border)
                    .text_color(status_color)
                    .text_xs()
                    .child(self.status.clone()),
            )
    }
}
