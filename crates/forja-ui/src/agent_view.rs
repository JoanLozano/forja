//! Panel del agente: conversacion con Claude Code por ACP, permisos y cambios.
//!
//! La sesion vive en `forja-core` (`agent::AgentSession`); aqui solo se dibuja el
//! `Transcript` y se traducen clics y teclas en ordenes. El adaptador solo se lanza
//! al abrir el panel la primera vez.

use std::collections::HashSet;
use std::path::PathBuf;

use crate::changes_view::{ChangesEvent, ChangesView};
use forja_core::agent::{
    self, Adapter, AgentCommand, AgentConfig, AgentSession, Changes, ChoiceKind, Entry, Event,
    FileDiff, PermissionRequest, PlanStatus, StopReason, ToolEntry, ToolStatus, Transcript, Update,
};
use forja_core::toolchain::node::{self, Dist, HttpTransport, NodeInstaller, Platform};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::text::TextView;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, EventEmitter, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement, Render, ScrollHandle,
    StatefulInteractiveElement as _, Styled, Subscription, Task, Window, div, px,
};

/// Ancho del panel del agente.
pub(crate) const PANEL_WIDTH: f32 = 440.;

/// Lineas de salida de una herramienta que se muestran sin desplegar.
const TOOL_TEXT_LINES: usize = 8;

/// Lo que el panel comunica a la ventana.
pub(crate) enum AgentViewEvent {
    /// Termino una herramienta o un turno: puede haber archivos cambiados en disco.
    DiskChanged,
    /// Abrir este archivo en el editor.
    Open(PathBuf),
    /// Ejecutar esta linea en la terminal (el login de Claude).
    RunInTerminal(String),
}

/// En que punto esta el panel.
#[derive(Clone, PartialEq, Eq)]
enum Phase {
    /// Falta instalar el adaptador (o Node); el texto dice por que.
    NeedsInstall(String),
    /// Instalando el adaptador.
    Installing,
    /// Lanzando el agente y abriendo la sesion.
    Starting,
    /// Esperando un mensaje del usuario.
    Ready,
    /// El agente esta trabajando.
    Busy,
    /// El agente pide iniciar sesion.
    NeedsLogin,
    /// La sesion termino o no pudo empezar.
    Closed(String),
}

pub(crate) struct AgentView {
    root: PathBuf,
    phase: Phase,
    agent_name: Option<String>,
    session: Option<AgentSession>,
    transcript: Transcript,
    permissions: Vec<PermissionRequest>,
    /// Archivos que el agente anuncio que cambia, con su texto de antes.
    changes: Changes,
    changes_view: Entity<ChangesView>,
    /// Pestana visible: conversacion o cambios.
    showing_changes: bool,
    /// Indices de razonamientos y herramientas desplegados.
    expanded: HashSet<usize>,
    input: Entity<TextareaState>,
    scroll: ScrollHandle,
    pump: Option<Task<()>>,
    install_task: Option<Task<()>>,
    _input_events: Subscription,
    _changes_events: Subscription,
}

impl EventEmitter<AgentViewEvent> for AgentView {}

impl AgentView {
    pub(crate) fn new(root: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("Pide algo al agente (Enter envia, Shift+Enter salta de linea)")
                .auto_grow(2, 8)
                .submit_on_enter(true)
        });
        let input_events =
            cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { shift: false, .. } = event {
                    this.send(window, cx);
                }
            });
        let changes_view = cx.new(|cx| ChangesView::new(root.clone(), cx));
        let changes_events = cx.subscribe(&changes_view, |_, _, event: &ChangesEvent, cx| {
            let ChangesEvent::Open(path) = event;
            cx.emit(AgentViewEvent::Open(path.clone()));
        });
        let mut this = Self {
            root,
            phase: Phase::Starting,
            agent_name: None,
            session: None,
            transcript: Transcript::new(),
            permissions: Vec::new(),
            changes: Changes::new(),
            changes_view,
            showing_changes: false,
            expanded: HashSet::new(),
            input,
            scroll: ScrollHandle::new(),
            pump: None,
            install_task: None,
            _input_events: input_events,
            _changes_events: changes_events,
        };
        this.start(cx);
        this
    }

    /// Da el foco a la caja de texto.
    pub(crate) fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    /// Lanza el agente si esta instalado; si no, pide instalarlo.
    fn start(&mut self, cx: &mut Context<Self>) {
        self.session = None;
        self.pump = None;
        self.permissions.clear();
        let command = match launch() {
            Ok(command) => command,
            Err(agent::Error::NotInstalled | agent::Error::NodeTooOld(_)) => {
                self.phase = Phase::NeedsInstall(
                    "Falta el adaptador de Claude Code para hablar con el agente.".to_owned(),
                );
                cx.notify();
                return;
            }
            Err(e) => {
                self.phase = Phase::Closed(e.to_string());
                cx.notify();
                return;
            }
        };
        let session = match AgentSession::spawn(&command, self.root.clone()) {
            Ok(session) => session,
            Err(e) => {
                self.phase = Phase::Closed(e.to_string());
                cx.notify();
                return;
            }
        };
        let events = session.events();
        self.session = Some(session);
        self.phase = Phase::Starting;
        self.pump = Some(cx.spawn(async move |this, cx| {
            while let Ok(event) = events.recv().await {
                if this.update(cx, |this, cx| this.handle(event, cx)).is_err() {
                    break;
                }
            }
        }));
        cx.notify();
    }

    fn handle(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Ready { agent } => {
                self.agent_name = agent;
                self.phase = Phase::Ready;
            }
            Event::Update(update) => {
                let finished = self.track(&update);
                self.transcript.apply(update);
                if finished {
                    self.disk_changed(cx);
                }
            }
            Event::Permission(request) => {
                self.track_diffs(&request.diffs);
                self.permissions.push(request);
            }
            Event::PermissionClosed(id) => self.permissions.retain(|p| p.id != id),
            Event::FileWritten(diff) => {
                self.track_diffs(std::slice::from_ref(&diff));
                self.disk_changed(cx);
            }
            Event::TurnEnded(reason) => {
                self.disk_changed(cx);
                if reason != StopReason::EndTurn {
                    self.transcript.push_notice(capitalize(reason.label()));
                }
                self.permissions.clear();
                self.phase = Phase::Ready;
            }
            Event::AuthRequired { .. } => {
                self.session = None;
                self.permissions.clear();
                self.phase = Phase::NeedsLogin;
            }
            Event::Error(message) => {
                self.transcript.push_notice(format!("Error: {message}"));
                if self.phase == Phase::Busy {
                    self.phase = Phase::Ready;
                }
            }
            Event::Closed => {
                self.session = None;
                self.permissions.clear();
                if !matches!(self.phase, Phase::NeedsLogin | Phase::Closed(_)) {
                    self.phase = Phase::Closed("El agente se cerro.".to_owned());
                }
            }
        }
        self.scroll.scroll_to_bottom();
        cx.notify();
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.phase != Phase::Ready {
            return;
        }
        let text = self.input.read(cx).value().trim().to_owned();
        if text.is_empty() {
            return;
        }
        let Some(session) = &self.session else {
            return;
        };
        if !session.prompt(text.clone()) {
            return;
        }
        self.transcript.push_user(text);
        self.phase = Phase::Busy;
        self.input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.scroll.scroll_to_bottom();
        cx.notify();
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = &self.session {
            session.cancel();
        }
        cx.notify();
    }

    fn answer(&mut self, id: u64, choice: Option<String>, cx: &mut Context<Self>) {
        if let Some(session) = &self.session {
            session.answer(id, choice);
        }
        self.permissions.retain(|p| p.id != id);
        cx.notify();
    }

    /// Sigue los archivos que anuncia una herramienta. Devuelve si la herramienta
    /// termino (y puede haber cambiado el disco).
    fn track(&mut self, update: &Update) -> bool {
        let (Update::ToolStarted { patch, .. } | Update::ToolUpdated { patch, .. }) = update else {
            return false;
        };
        if let Some(diffs) = &patch.diffs {
            self.track_diffs(diffs);
        }
        matches!(
            patch.status,
            Some(ToolStatus::Completed | ToolStatus::Failed)
        )
    }

    fn track_diffs(&mut self, diffs: &[FileDiff]) {
        for diff in diffs.iter().filter(|d| d.path.starts_with(&self.root)) {
            self.changes.track(diff);
        }
    }

    /// Relee los cambios y avisa a la ventana para que recargue pestanas.
    fn disk_changed(&mut self, cx: &mut Context<Self>) {
        let list = self.changes.list();
        self.changes_view
            .update(cx, |view, cx| view.set_list(list, cx));
        cx.emit(AgentViewEvent::DiskChanged);
    }

    fn show_changes(&mut self, show: bool, cx: &mut Context<Self>) {
        self.showing_changes = show;
        if show {
            let list = self.changes.list();
            self.changes_view
                .update(cx, |view, cx| view.set_list(list, cx));
        }
        cx.notify();
    }

    /// Nueva sesion: cierra la actual y empieza de cero.
    fn restart(&mut self, cx: &mut Context<Self>) {
        self.changes = Changes::new();
        self.changes_view
            .update(cx, |view, cx| view.set_list(Vec::new(), cx));
        self.transcript = Transcript::new();
        self.expanded.clear();
        self.start(cx);
    }

    fn install(&mut self, cx: &mut Context<Self>) {
        self.phase = Phase::Installing;
        cx.notify();
        let task = cx.background_spawn(async move { install_adapter() });
        self.install_task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.install_task = None;
                match result {
                    Ok(()) => this.start(cx),
                    Err(message) => {
                        this.phase = Phase::NeedsInstall(format!(
                            "No se pudo instalar el adaptador: {message}"
                        ));
                        cx.notify();
                    }
                }
            });
        }));
    }

    /// Lanza el login de Claude en la terminal de la ventana.
    fn login(&mut self, cx: &mut Context<Self>) {
        match login_command() {
            Ok(command) => cx.emit(AgentViewEvent::RunInTerminal(command.shell_line())),
            Err(e) => {
                self.transcript
                    .push_notice(format!("No se pudo preparar el login: {e}"));
                cx.notify();
            }
        }
    }

    fn toggle(&mut self, index: usize, cx: &mut Context<Self>) {
        if !self.expanded.remove(&index) {
            self.expanded.insert(index);
        }
        cx.notify();
    }
}

fn launch() -> agent::Result<AgentCommand> {
    let config = AgentConfig::load(&AgentConfig::default_path()?)?;
    let adapter = Adapter::at_default_root()?;
    let node = agent::find_node(&node::default_root()?, Platform::current()?)?;
    AgentCommand::resolve(&config, &adapter, node.as_ref())
}

fn login_command() -> agent::Result<AgentCommand> {
    let config = AgentConfig::load(&AgentConfig::default_path()?)?;
    let adapter = Adapter::at_default_root()?;
    let node = agent::find_node(&node::default_root()?, Platform::current()?)?;
    AgentCommand::login(&config, &adapter, node.as_ref(), false)
}

fn install_adapter() -> Result<(), String> {
    let run = || -> agent::Result<()> {
        let platform = Platform::current()?;
        let root = node::default_root()?;
        let installer = NodeInstaller::new(
            root.clone(),
            HttpTransport::new()?,
            Dist::default(),
            platform,
        );
        let node = agent::ensure_node(&installer, &root, platform)?;
        Adapter::at_default_root()?.install(&node)?;
        Ok(())
    };
    run().map_err(|e| e.to_string())
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// Lineas de la salida de una herramienta sin las vallas de bloque de codigo
/// (```` ``` ```` / ```` ```console ````) con que la envuelve el agente.
fn unfenced(text: &str) -> Vec<&str> {
    text.lines()
        .filter(|line| !line.trim_start().starts_with("```"))
        .collect()
}

fn first_line(text: &str) -> &str {
    text.lines().find(|l| !l.trim().is_empty()).unwrap_or("")
}

impl AgentView {
    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let (label, color) = match &self.phase {
            Phase::NeedsInstall(_) => ("sin instalar", theme.warning),
            Phase::Installing => ("instalando...", theme.info),
            Phase::Starting => ("conectando...", theme.info),
            Phase::Ready => ("listo", theme.success),
            Phase::Busy => ("trabajando...", theme.info),
            Phase::NeedsLogin => ("falta iniciar sesion", theme.warning),
            Phase::Closed(_) => ("cerrado", theme.danger),
        };
        let name = self
            .agent_name
            .clone()
            .unwrap_or_else(|| "Claude Code".to_owned());
        let busy = self.phase == Phase::Busy;
        let can_restart = !matches!(self.phase, Phase::Installing | Phase::NeedsInstall(_));
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(10.))
            .py(px(6.))
            .border_b_1()
            .border_color(theme.border)
            .child(div().font_weight(FontWeight::SEMIBOLD).child("Agente"))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(name),
            )
            .child(div().text_xs().text_color(color).child(label))
            .when_some(busy.then_some(()), |row, ()| {
                row.child(
                    Button::new("detener")
                        .danger()
                        .xsmall()
                        .label("Detener")
                        .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
                )
            })
            .when_some(can_restart.then_some(()), |row, ()| {
                row.child(
                    Button::new("nueva-sesion")
                        .ghost()
                        .xsmall()
                        .label("Nueva")
                        .tooltip("Cierra esta sesion y empieza otra")
                        .on_click(cx.listener(|this, _, _, cx| this.restart(cx))),
                )
            })
    }

    fn render_entry(&self, index: usize, entry: &Entry, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        match entry {
            Entry::User(text) => div()
                .flex()
                .justify_end()
                .child(
                    div()
                        .max_w(px(PANEL_WIDTH - 60.))
                        .px(px(10.))
                        .py(px(6.))
                        .rounded(px(6.))
                        .bg(theme.secondary)
                        .child(text.clone()),
                )
                .into_any_element(),
            Entry::Agent(text) => {
                TextView::markdown(("respuesta", index), text.clone()).into_any_element()
            }
            Entry::Thought(text) => {
                let open = self.expanded.contains(&index);
                let body = if open {
                    text.clone()
                } else {
                    format!("{} …", first_line(text))
                };
                div()
                    .id(("pensamiento", index))
                    .text_xs()
                    .italic()
                    .text_color(theme.muted_foreground)
                    .cursor_pointer()
                    .child(body)
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle(index, cx)))
                    .into_any_element()
            }
            Entry::Tool(tool) => self.render_tool(index, tool, cx),
            Entry::Plan(items) => div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .p(px(8.))
                .rounded(px(6.))
                .border_1()
                .border_color(theme.border)
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Plan"),
                )
                .children(items.iter().map(|item| {
                    let mark = match item.status {
                        PlanStatus::Completed => "✓",
                        PlanStatus::InProgress => "▸",
                        PlanStatus::Pending => "○",
                    };
                    div().text_xs().child(format!("{mark} {}", item.content))
                }))
                .into_any_element(),
            Entry::Notice(text) => div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(text.clone())
                .into_any_element(),
        }
    }

    fn render_tool(&self, index: usize, tool: &ToolEntry, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let status_color = match tool.status {
            ToolStatus::Pending => theme.muted_foreground,
            ToolStatus::InProgress => theme.info,
            ToolStatus::Completed => theme.success,
            ToolStatus::Failed => theme.danger,
        };
        let open = self.expanded.contains(&index);
        let lines = unfenced(&tool.text);
        let hidden = lines.len().saturating_sub(TOOL_TEXT_LINES);
        let shown = if open || hidden == 0 {
            lines.join("\n")
        } else {
            lines[..TOOL_TEXT_LINES].join("\n")
        };
        let title = if tool.title.is_empty() {
            tool.kind.label().to_owned()
        } else {
            tool.title.clone()
        };
        div()
            .id(("herramienta", index))
            .flex()
            .flex_col()
            .gap(px(4.))
            .p(px(8.))
            .rounded(px(6.))
            .border_1()
            .border_color(theme.border)
            .bg(theme.muted)
            .child(
                div()
                    .flex()
                    .gap(px(6.))
                    .text_xs()
                    .child(
                        div()
                            .text_color(theme.muted_foreground)
                            .child(tool.kind.label()),
                    )
                    .child(div().flex_1().min_w_0().truncate().child(title))
                    .child(div().text_color(status_color).child(tool.status.label())),
            )
            .children(tool.diffs.iter().map(|diff| {
                let verb = if diff.old_text.is_some() {
                    "modifica"
                } else {
                    "crea"
                };
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!("{verb} {}", self.relative(&diff.path)))
            }))
            .when_some((!shown.is_empty()).then_some(shown), |card, shown| {
                card.child(
                    div()
                        .text_xs()
                        .font_family("monospace")
                        .whitespace_normal()
                        .child(shown),
                )
            })
            .when_some((hidden > 0).then_some(()), |card, ()| {
                card.child(
                    div()
                        .id(("ver-mas", index))
                        .text_xs()
                        .text_color(theme.link)
                        .cursor_pointer()
                        .child(if open {
                            "Ver menos".to_owned()
                        } else {
                            format!("Ver {hidden} lineas mas")
                        })
                        .on_click(cx.listener(move |this, _, _, cx| this.toggle(index, cx))),
                )
            })
            .into_any_element()
    }

    fn render_permission(&self, request: &PermissionRequest, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let id = request.id;
        let buttons = request.choices.iter().enumerate().map(|(i, choice)| {
            let option = choice.id.clone();
            let button = Button::new(("permiso", id * 16 + i as u64))
                .xsmall()
                .label(choice.name.clone())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.answer(id, Some(option.clone()), cx);
                }));
            match choice.kind {
                ChoiceKind::AllowOnce => button.primary(),
                ChoiceKind::AllowAlways => button.outline(),
                ChoiceKind::RejectOnce | ChoiceKind::RejectAlways => button.ghost(),
            }
        });
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .p(px(10.))
            .rounded(px(6.))
            .border_1()
            .border_color(theme.warning)
            .child(
                div()
                    .text_xs()
                    .text_color(theme.warning)
                    .child("El agente pide permiso"),
            )
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(request.title.clone()),
            )
            .when_some(
                (!request.detail.is_empty()).then(|| request.detail.clone()),
                |card, detail| card.child(div().text_xs().font_family("monospace").child(detail)),
            )
            .children(request.diffs.iter().map(|diff| {
                let verb = if diff.old_text.is_some() {
                    "Modifica"
                } else {
                    "Crea"
                };
                div()
                    .text_xs()
                    .child(format!("{verb} {}", self.relative(&diff.path)))
            }))
            .child(div().flex().flex_wrap().gap(px(6.)).children(buttons))
            .into_any_element()
    }

    /// Ruta relativa a la carpeta del repo, si esta dentro.
    fn relative(&self, path: &std::path::Path) -> String {
        path.strip_prefix(&self.root)
            .unwrap_or(path)
            .display()
            .to_string()
    }

    fn render_login(cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child("El agente pide iniciar sesion en Claude.")
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("Iniciar sesion abre el login de Claude en la terminal (y el navegador). Cuando termines, pulsa Reintentar."),
        )
        .child(
            div()
                .flex()
                .gap(px(6.))
                .child(
                    Button::new("login")
                        .primary()
                        .small()
                        .label("Iniciar sesion")
                        .on_click(cx.listener(|this, _, _, cx| this.login(cx))),
                )
                .child(
                    Button::new("reintentar")
                        .small()
                        .label("Reintentar")
                        .on_click(cx.listener(|this, _, _, cx| this.restart(cx))),
                ),
        )
        .into_any_element()
    }

    fn render_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let entries: Vec<AnyElement> = self
            .transcript
            .entries()
            .iter()
            .enumerate()
            .map(|(i, e)| self.render_entry(i, e, cx))
            .collect();
        let permissions: Vec<AnyElement> = self
            .permissions
            .iter()
            .map(|p| self.render_permission(p, cx))
            .collect();
        let theme = cx.theme();
        let message = |text: String| {
            div()
                .text_color(theme.muted_foreground)
                .child(text)
                .into_any_element()
        };
        match &self.phase {
            Phase::NeedsInstall(reason) => div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(reason.clone())
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(format!(
                            "Forja descarga Node LTS (si no hay uno 22+) y {}@{} en tu carpeta de usuario. No toca el PATH ni los repos.",
                            agent::PACKAGE,
                            agent::VERSION
                        )),
                )
                .child(
                    Button::new("instalar")
                        .primary()
                        .small()
                        .label("Instalar")
                        .on_click(cx.listener(|this, _, _, cx| this.install(cx))),
                )
                .into_any_element(),
            Phase::Installing => {
                message("Instalando el adaptador; puede tardar un par de minutos...".to_owned())
            }
            Phase::NeedsLogin => Self::render_login(cx),
            Phase::Closed(reason) => div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .children(entries)
                .child(div().text_color(theme.danger).child(reason.clone()))
                .child(
                    Button::new("reabrir")
                        .small()
                        .label("Abrir otra sesion")
                        .on_click(cx.listener(|this, _, _, cx| this.restart(cx))),
                )
                .into_any_element(),
            Phase::Starting | Phase::Ready | Phase::Busy => {
                if entries.is_empty() && permissions.is_empty() {
                    return message(match self.phase {
                        Phase::Starting => "Abriendo la sesion con el agente...".to_owned(),
                        _ => format!(
                            "Sesion abierta en {}. Pide lo que necesites: el agente te pedira permiso antes de cambiar archivos o ejecutar comandos.",
                            self.root.display()
                        ),
                    });
                }
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .children(entries)
                    .children(permissions)
                    .into_any_element()
            }
        }
    }
}

impl Render for AgentView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let header = self.render_header(cx);
        let changed = self.changes_view.read(cx).len();
        let tabs = TabBar::new("agente-pestanas")
            .child(Tab::new().label("Conversacion"))
            .child(Tab::new().label(if changed == 0 {
                "Cambios".to_owned()
            } else {
                format!("Cambios ({changed})")
            }))
            .selected_index(usize::from(self.showing_changes))
            .on_click(cx.listener(|this, index: &usize, _, cx| {
                this.show_changes(*index == 1, cx);
            }));
        let content = if self.showing_changes {
            div()
                .flex_1()
                .min_h_0()
                .child(self.changes_view.clone())
                .into_any_element()
        } else {
            div()
                .id("conversacion")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .p(px(10.))
                .child(self.render_body(cx))
                .into_any_element()
        };
        let ready = self.phase == Phase::Ready;
        let theme = cx.theme();
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.background)
            .child(header)
            .child(tabs)
            .child(content)
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .p(px(8.))
                    .border_t_1()
                    .border_color(theme.border)
                    .child(Textarea::new(&self.input).disabled(!ready))
                    .child(
                        div().flex().justify_end().child(
                            Button::new("enviar")
                                .primary()
                                .small()
                                .label("Enviar")
                                .disabled(!ready)
                                .on_click(cx.listener(|this, _, window, cx| this.send(window, cx))),
                        ),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{capitalize, first_line, unfenced};

    #[test]
    fn quita_las_vallas_de_codigo() {
        assert_eq!(unfenced("```console\nhola\n```"), ["hola"]);
        assert_eq!(unfenced("a\nb"), ["a", "b"]);
    }

    #[test]
    fn textos_cortos() {
        assert_eq!(capitalize("turno terminado"), "Turno terminado");
        assert_eq!(capitalize(""), "");
        assert_eq!(first_line("\n\n  pienso\nmas"), "  pienso");
    }
}
