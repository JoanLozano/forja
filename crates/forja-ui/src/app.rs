//! Ventana principal: panel lateral, area de trabajo y barra de estado.

use std::path::PathBuf;

use forja_core::workspace::{self, FileTree};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::{
    App, AppContext, Bounds, Context, Entity, Focusable as _, InteractiveElement as _, IntoElement,
    KeyBinding, ParentElement, PromptLevel, Render, SharedString, Styled, Subscription, TaskExt,
    TitlebarOptions, Window, WindowBounds, WindowOptions, actions, div, px, size,
};

actions!(
    forja,
    [
        /// Guarda la pestana activa.
        SaveFile,
        /// Cierra la pestana activa.
        CloseTab,
        /// Pasa a la pestana siguiente.
        NextTab,
        /// Pasa a la pestana anterior.
        PrevTab,
        /// Abre o cierra el panel inferior (terminal y puertos).
        ToggleTerminal,
        /// Abre o cierra el panel del agente.
        ToggleAgent,
    ]
);

/// Contexto de teclado de la ventana.
const KEY_CONTEXT: &str = "Workbench";

// `secondary-` no sirve aqui: `KeyBinding::new` no conoce el sistema operativo.
#[cfg(target_os = "macos")]
const SAVE_KEY: &str = "cmd-s";
#[cfg(target_os = "macos")]
const CLOSE_KEY: &str = "cmd-w";
#[cfg(not(target_os = "macos"))]
const SAVE_KEY: &str = "ctrl-s";
#[cfg(not(target_os = "macos"))]
const CLOSE_KEY: &str = "ctrl-w";

fn bind_keys(cx: &mut App) {
    cx.bind_keys(key_bindings());
}

/// Ancho del panel lateral del arbol.
const SIDEBAR_WIDTH: f32 = 280.;

fn key_bindings() -> [KeyBinding; 7] {
    [
        KeyBinding::new(SAVE_KEY, SaveFile, Some(KEY_CONTEXT)),
        KeyBinding::new(CLOSE_KEY, CloseTab, Some(KEY_CONTEXT)),
        KeyBinding::new("ctrl-tab", NextTab, Some(KEY_CONTEXT)),
        KeyBinding::new("ctrl-shift-tab", PrevTab, Some(KEY_CONTEXT)),
        // Ctrl+` como en VS Code; en teclados espanoles el acento grave es tecla
        // muerta, asi que tambien Ctrl+J.
        KeyBinding::new("ctrl-`", ToggleTerminal, Some(KEY_CONTEXT)),
        KeyBinding::new("ctrl-j", ToggleTerminal, Some(KEY_CONTEXT)),
        KeyBinding::new("ctrl-shift-a", ToggleAgent, Some(KEY_CONTEXT)),
    ]
}

use crate::agent_view::{self, AgentView, AgentViewEvent};
use crate::editor_pane::{EditorPane, PaneEvent};
use crate::ports_view::PortsView;
use crate::terminal_view::{self, TerminalView};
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
            crate::languages::register();
            tree_view::bind_keys(cx);
            bind_keys(cx);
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

/// Pestanas del panel inferior.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PanelTab {
    Terminal,
    Ports,
}

/// Panel lateral del agente.
struct AgentPanel {
    view: Entity<AgentView>,
    open: bool,
    _events: Subscription,
}

/// Contenido de la ventana principal.
struct Workbench {
    root: PathBuf,
    tree: Entity<TreeView>,
    /// Panel inferior: abierto o no y pestana activa.
    panel_open: bool,
    panel_tab: PanelTab,
    /// Se crean la primera vez que se muestra su pestana.
    terminal: Option<Entity<TerminalView>>,
    ports: Option<Entity<PortsView>>,
    pane: Entity<EditorPane>,
    /// Panel del agente: se crea (y lanza el agente) la primera vez que se abre.
    agent: Option<AgentPanel>,
    status: SharedString,
    status_is_error: bool,
    /// Ya se confirmo cerrar la ventana aunque hubiera cambios.
    closing: bool,
    _subscriptions: [Subscription; 2],
}

impl Workbench {
    fn new(tree: FileTree, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let root = tree.root().to_path_buf();
        let status = root.display().to_string().into();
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
        let this = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            this.update(cx, |this, cx| this.should_close(window, cx))
                .unwrap_or(true)
        });
        Self {
            root,
            tree,
            panel_open: false,
            panel_tab: PanelTab::Terminal,
            terminal: None,
            ports: None,
            pane,
            agent: None,
            status,
            status_is_error: false,
            closing: false,
            _subscriptions: [tree_events, pane_events],
        }
    }

    /// Antes de cerrar la ventana: si hay cambios sin guardar, pregunta y la cierra
    /// despues segun la respuesta.
    fn should_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let dirty = self.pane.read(cx).dirty_count();
        if self.closing || dirty == 0 {
            return true;
        }
        let message = if dirty == 1 {
            "Hay 1 archivo con cambios sin guardar.".to_owned()
        } else {
            format!("Hay {dirty} archivos con cambios sin guardar.")
        };
        let answer = window.prompt(
            PromptLevel::Warning,
            &message,
            Some("¿Quieres guardarlos antes de cerrar?"),
            &["Guardar todo", "Descartar", "Cancelar"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let Ok(choice) = answer.await else { return };
            this.update_in(cx, |this, window, cx| {
                let close = match choice {
                    0 => this.pane.update(cx, |pane, cx| pane.save_all(window, cx)),
                    1 => true,
                    _ => false,
                };
                if close {
                    this.closing = true;
                    window.remove_window();
                }
            })
            .ok();
        })
        .detach();
        false
    }

    /// Abre el panel inferior en su ultima pestana, o lo cierra.
    fn toggle_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.panel_open = !self.panel_open;
        if self.panel_open {
            self.show_tab(self.panel_tab, window, cx);
        } else {
            if let Some(ports) = &self.ports {
                ports.update(cx, |ports, cx| ports.set_visible(false, cx));
            }
            self.tree.focus_handle(cx).focus(window, cx);
            cx.notify();
        }
    }

    /// Muestra una pestana del panel, creando su contenido la primera vez.
    fn show_tab(&mut self, tab: PanelTab, window: &mut Window, cx: &mut Context<Self>) {
        self.panel_tab = tab;
        if let Some(ports) = &self.ports {
            ports.update(cx, |ports, cx| {
                ports.set_visible(tab == PanelTab::Ports, cx);
            });
        }
        match tab {
            PanelTab::Terminal => {
                let terminal = self.terminal.get_or_insert_with(|| {
                    let shims = forja_core::toolchain::shim::shims_dir()
                        .ok()
                        .filter(|dir| dir.is_dir());
                    let root = self.root.clone();
                    cx.new(|cx| TerminalView::new(root, shims, cx))
                });
                terminal.focus_handle(cx).focus(window, cx);
            }
            PanelTab::Ports => {
                if self.ports.is_none() {
                    let ports = cx.new(|cx| PortsView::new(window, cx));
                    ports.update(cx, |ports, cx| ports.set_visible(true, cx));
                    self.ports = Some(ports);
                }
            }
        }
        cx.notify();
    }

    /// Abre o cierra el panel del agente; la primera vez lanza el agente.
    fn toggle_agent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let panel = self.agent.get_or_insert_with(|| {
            let root = self.root.clone();
            let view = cx.new(|cx| AgentView::new(root, window, cx));
            let events = cx.subscribe_in(
                &view,
                window,
                |this, _view, event: &AgentViewEvent, window, cx| match event {
                    AgentViewEvent::FileWritten(path) => this.agent_wrote(path, window, cx),
                    AgentViewEvent::RunInTerminal(line) => this.run_in_terminal(line, window, cx),
                },
            );
            AgentPanel {
                view,
                open: false,
                _events: events,
            }
        });
        panel.open = !panel.open;
        if panel.open {
            let view = panel.view.clone();
            view.update(cx, |view, cx| view.focus(window, cx));
        } else {
            self.tree.focus_handle(cx).focus(window, cx);
        }
        cx.notify();
    }

    /// Abre el panel inferior en la terminal y ejecuta `line` en ella.
    fn run_in_terminal(&mut self, line: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.panel_open = true;
        self.show_tab(PanelTab::Terminal, window, cx);
        if let Some(terminal) = &self.terminal {
            terminal.update(cx, |terminal, cx| terminal.run_line(line, cx));
        }
    }

    fn agent_open(&self) -> bool {
        self.agent.as_ref().is_some_and(|panel| panel.open)
    }

    /// El agente escribio un archivo: se avisa en la barra de estado.
    fn agent_wrote(
        &mut self,
        path: &std::path::Path,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shown = path
            .strip_prefix(&self.root)
            .unwrap_or(path)
            .display()
            .to_string();
        self.set_status(format!("El agente escribio {shown}"), false, cx);
    }

    fn render_panel(&self, cx: &mut Context<Self>) -> Option<gpui_kit::Div> {
        if !self.panel_open {
            return None;
        }
        let theme = cx.theme();
        let tabs = TabBar::new("panel-inferior")
            .child(Tab::new().label("Terminal"))
            .child(Tab::new().label("Puertos"))
            .selected_index(match self.panel_tab {
                PanelTab::Terminal => 0,
                PanelTab::Ports => 1,
            })
            .on_click(cx.listener(|this, index: &usize, window, cx| {
                let tab = if *index == 0 {
                    PanelTab::Terminal
                } else {
                    PanelTab::Ports
                };
                this.show_tab(tab, window, cx);
            }));
        let body = div().h(px(terminal_view::PANEL_HEIGHT));
        let body = match self.panel_tab {
            PanelTab::Terminal => body.children(self.terminal.clone()),
            PanelTab::Ports => body.children(self.ports.clone()),
        };
        Some(
            div()
                .flex_none()
                .flex()
                .flex_col()
                .border_t_1()
                .border_color(theme.border)
                .child(tabs)
                .child(body),
        )
    }

    fn set_status(&mut self, message: String, is_error: bool, cx: &mut Context<Self>) {
        self.status = message.into();
        self.status_is_error = is_error;
        cx.notify();
    }
}

impl Render for Workbench {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let terminal = self
            .terminal
            .clone()
            .filter(|_| self.panel_open && self.panel_tab == PanelTab::Terminal);
        if let Some(terminal) = &terminal {
            let mut width = window.viewport_size().width - px(SIDEBAR_WIDTH);
            if self.agent_open() {
                width -= px(agent_view::PANEL_WIDTH);
            }
            terminal.update(cx, |terminal, cx| terminal.fit(width, window, cx));
        }
        let panel = self.render_panel(cx);
        let theme = cx.theme();
        let status_color = if self.status_is_error {
            theme.danger
        } else {
            theme.muted_foreground
        };
        div()
            .key_context(KEY_CONTEXT)
            .on_action(cx.listener(|this, _: &SaveFile, window, cx| {
                this.pane
                    .update(cx, |pane, cx| pane.save_active(window, cx));
            }))
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| {
                this.pane
                    .update(cx, |pane, cx| pane.close_active(window, cx));
            }))
            .on_action(cx.listener(|this, _: &NextTab, window, cx| {
                this.pane.update(cx, |pane, cx| pane.next_tab(window, cx));
            }))
            .on_action(cx.listener(|this, _: &PrevTab, window, cx| {
                this.pane.update(cx, |pane, cx| pane.prev_tab(window, cx));
            }))
            .on_action(cx.listener(|this, _: &ToggleTerminal, window, cx| {
                this.toggle_panel(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleAgent, window, cx| {
                this.toggle_agent(window, cx);
            }))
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
                            .w(px(SIDEBAR_WIDTH))
                            .h_full()
                            .flex_none()
                            .bg(theme.sidebar)
                            .border_r_1()
                            .border_color(theme.sidebar_border)
                            .child(self.tree.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .child(div().flex_1().min_h_0().child(self.pane.clone()))
                            .children(panel),
                    )
                    .children(self.agent.as_ref().filter(|p| p.open).map(|panel| {
                        div()
                            .w(px(agent_view::PANEL_WIDTH))
                            .h_full()
                            .flex_none()
                            .border_l_1()
                            .border_color(theme.border)
                            .child(panel.view.clone())
                    })),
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

#[cfg(test)]
mod tests {
    #[test]
    fn key_bindings_parse() {
        // `KeyBinding::new` hace panic con un atajo mal escrito: mejor aqui que al arrancar.
        assert_eq!(super::key_bindings().len(), 7);
        assert_eq!(crate::tree_view::key_bindings().len(), 6);
    }
}
