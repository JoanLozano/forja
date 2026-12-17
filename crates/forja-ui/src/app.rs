//! Ventana principal: panel lateral, area de trabajo y barra de estado.

use std::path::PathBuf;

use forja_core::workspace::{self, FileTree};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AppContext, Bounds, Context, IntoElement, ParentElement, Render, SharedString, Styled, TaskExt,
    TitlebarOptions, Window, WindowBounds, WindowOptions, div, px, size,
};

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
            let bounds = Bounds::centered(None, size(px(1200.), px(800.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some(title.into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, move |_window, cx| {
                cx.new(|_cx| Workbench::new(tree))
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
    tree: FileTree,
    status: SharedString,
}

impl Workbench {
    fn new(tree: FileTree) -> Self {
        let status = tree.root().display().to_string().into();
        Self { tree, status }
    }
}

impl Render for Workbench {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let entries = self.tree.rows().len();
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
                            .bg(theme.sidebar)
                            .border_r_1()
                            .border_color(theme.sidebar_border)
                            .p(px(8.))
                            .child(format!("{entries} entradas")),
                    )
                    .child(div().flex_1().h_full()),
            )
            .child(
                div()
                    .px(px(8.))
                    .py(px(2.))
                    .bg(theme.status_bar)
                    .border_t_1()
                    .border_color(theme.border)
                    .text_color(theme.muted_foreground)
                    .text_xs()
                    .child(self.status.clone()),
            )
    }
}
