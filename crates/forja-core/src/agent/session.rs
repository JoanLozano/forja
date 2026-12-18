//! Sesion con un agente ACP (v1) en un hilo propio.
//!
//! La UI y la CLI hablan con la sesion por canales: le mandan ordenes
//! ([`AgentSession::prompt`], [`AgentSession::cancel`], [`AgentSession::answer`]) y
//! reciben [`Event`]. Los tipos de ACP no salen de este modulo.
//!
//! Forja ofrece al agente leer y escribir archivos de texto: las escrituras solo
//! se permiten dentro de la carpeta de la sesion, conservan el fin de linea y el
//! BOM, y se avisan con [`Event::FileWritten`]. Ningun permiso se aprueba solo.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::schema::{
    CancelNotification, ClientCapabilities, ContentBlock, FileSystemCapabilities, Implementation,
    InitializeRequest, NewSessionRequest, PermissionOptionKind, PlanEntryStatus, PromptRequest,
    ReadTextFileRequest, ReadTextFileResponse, RequestPermissionOutcome, RequestPermissionRequest,
    RequestPermissionResponse, SelectedPermissionOutcome, SessionModeState, SessionNotification,
    SessionUpdate, SetSessionModeRequest, StopReason as AcpStopReason, TextContent,
    ToolCallContent, ToolCallStatus, ToolKind as AcpToolKind, WriteTextFileRequest,
    WriteTextFileResponse,
};
use agent_client_protocol::{AcpAgent, AcpAgentConfig, Client, ConnectTo, ErrorCode};

use super::transcript::{FileDiff, PlanItem, PlanStatus, ToolKind, ToolPatch, ToolStatus, Update};
use super::{AgentCommand, Error, Result};

/// Por que termino un turno del agente.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    /// Termino normalmente.
    EndTurn,
    /// Se acabo el limite de tokens.
    MaxTokens,
    /// Demasiadas peticiones en un turno.
    MaxTurnRequests,
    /// El agente se nego a seguir.
    Refusal,
    /// Lo cancelo el usuario.
    Cancelled,
}

impl StopReason {
    /// Texto para mostrar.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::EndTurn => "turno terminado",
            Self::MaxTokens => "se alcanzo el limite de tokens",
            Self::MaxTurnRequests => "se alcanzo el limite de pasos del turno",
            Self::Refusal => "el agente se nego a continuar",
            Self::Cancelled => "cancelado",
        }
    }
}

/// Tipo de opcion de un permiso.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChoiceKind {
    /// Permitir esta vez.
    AllowOnce,
    /// Permitir siempre.
    AllowAlways,
    /// Rechazar esta vez.
    RejectOnce,
    /// Rechazar siempre.
    RejectAlways,
}

impl ChoiceKind {
    /// `true` si la opcion permite.
    #[must_use]
    pub fn allows(self) -> bool {
        matches!(self, Self::AllowOnce | Self::AllowAlways)
    }
}

/// Opcion que ofrece el agente al pedir permiso.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionChoice {
    /// Identificador que se devuelve al responder.
    pub id: String,
    /// Texto del boton.
    pub name: String,
    /// Tipo.
    pub kind: ChoiceKind,
}

/// Peticion de permiso pendiente de respuesta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionRequest {
    /// Identificador para [`AgentSession::answer`].
    pub id: u64,
    /// Herramienta a la que se refiere.
    pub tool_id: String,
    /// Que quiere hacer el agente.
    pub title: String,
    /// Tipo de herramienta.
    pub kind: ToolKind,
    /// Cambios propuestos, si los hay.
    pub diffs: Vec<FileDiff>,
    /// Texto extra (por ejemplo el comando a ejecutar).
    pub detail: String,
    /// Opciones.
    pub choices: Vec<PermissionChoice>,
}

/// Lo que la sesion comunica.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// Sesion creada; ya se pueden mandar mensajes.
    Ready {
        /// Nombre y version del agente, si los dio.
        agent: Option<String>,
    },
    /// Cambio en la conversacion.
    Update(Update),
    /// El agente pide permiso.
    Permission(PermissionRequest),
    /// Un permiso pendiente dejo de esperar respuesta (por cancelacion).
    PermissionClosed(u64),
    /// El agente escribio un archivo a traves de Forja.
    FileWritten(FileDiff),
    /// Termino el turno.
    TurnEnded(StopReason),
    /// El agente pide iniciar sesion.
    AuthRequired {
        /// Metodos que ofrece, legibles.
        methods: Vec<String>,
    },
    /// Error de la sesion o de un turno.
    Error(String),
    /// La conexion se cerro; la sesion no admite mas ordenes.
    Closed,
}

enum Command {
    Prompt(String),
    Cancel,
    Answer { id: u64, choice: Option<String> },
    Shutdown,
}

type Pending = Arc<Mutex<HashMap<u64, tokio::sync::oneshot::Sender<Option<String>>>>>;

/// Sesion con un agente. Al soltarla se cierra la conexion y el proceso.
pub struct AgentSession {
    commands: async_channel::Sender<Command>,
    events: async_channel::Receiver<Event>,
    thread: Option<JoinHandle<()>>,
}

impl AgentSession {
    /// Lanza el agente con `command` y abre una sesion en `cwd`.
    ///
    /// # Errors
    /// [`Error::Io`] si no se pudo crear el hilo.
    pub fn spawn(command: &AgentCommand, cwd: PathBuf) -> Result<Self> {
        let mut config = AcpAgentConfig::new(command.program.clone()).args(command.args.clone());
        for (name, value) in &command.env {
            config = config.env(name.clone(), value.to_string_lossy().into_owned());
        }
        Self::spawn_with(AcpAgent::new(config), cwd)
    }

    /// Como [`Self::spawn`] pero con un transporte cualquiera (pruebas).
    ///
    /// # Errors
    /// [`Error::Io`] si no se pudo crear el hilo.
    pub fn spawn_with(transport: impl ConnectTo<Client> + 'static, cwd: PathBuf) -> Result<Self> {
        let (command_tx, command_rx) = async_channel::unbounded();
        let (event_tx, event_rx) = async_channel::unbounded();
        let thread = std::thread::Builder::new()
            .name("forja-agente".into())
            .spawn(move || {
                let runtime = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => runtime,
                    Err(e) => {
                        let _ = event_tx.send_blocking(Event::Error(e.to_string()));
                        let _ = event_tx.send_blocking(Event::Closed);
                        return;
                    }
                };
                let result = runtime.block_on(run(transport, cwd, event_tx.clone(), command_rx));
                if let Err(e) = result {
                    let _ = event_tx.send_blocking(Event::Error(describe(&e)));
                }
                let _ = event_tx.send_blocking(Event::Closed);
            })
            .map_err(|source| Error::Io {
                path: PathBuf::from("forja-agente"),
                source,
            })?;
        Ok(Self {
            commands: command_tx,
            events: event_rx,
            thread: Some(thread),
        })
    }

    /// Canal de eventos (se puede clonar y esperar desde otro hilo o tarea).
    #[must_use]
    pub fn events(&self) -> async_channel::Receiver<Event> {
        self.events.clone()
    }

    /// Manda un mensaje del usuario. Devuelve `false` si la sesion ya se cerro.
    pub fn prompt(&self, text: impl Into<String>) -> bool {
        self.commands
            .send_blocking(Command::Prompt(text.into()))
            .is_ok()
    }

    /// Cancela el turno en curso y los permisos pendientes.
    pub fn cancel(&self) {
        let _ = self.commands.send_blocking(Command::Cancel);
    }

    /// Responde a un permiso: `Some(id de opcion)` o `None` para cancelarlo.
    pub fn answer(&self, id: u64, choice: Option<String>) {
        let _ = self.commands.send_blocking(Command::Answer { id, choice });
    }
}

impl Drop for AgentSession {
    fn drop(&mut self) {
        let _ = self.commands.send_blocking(Command::Shutdown);
        self.commands.close();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn describe(error: &agent_client_protocol::Error) -> String {
    match &error.data {
        Some(data) if !data.is_null() => format!("{} ({data})", error.message),
        _ => error.message.clone(),
    }
}

#[allow(clippy::too_many_lines)]
async fn run(
    transport: impl ConnectTo<Client> + 'static,
    cwd: PathBuf,
    events: async_channel::Sender<Event>,
    commands: async_channel::Receiver<Command>,
) -> std::result::Result<(), agent_client_protocol::Error> {
    let pending: Pending = Arc::default();
    let next_id = Arc::new(AtomicU64::new(1));
    let root = normalize(&cwd);

    let notify_events = events.clone();
    let permission_events = events.clone();
    let permission_pending = pending.clone();
    let write_events = events.clone();
    let write_root = root.clone();

    Client
        .v1()
        .name("forja")
        .on_receive_notification(
            async move |notification: SessionNotification, _cx| {
                if let Some(update) = translate(notification.update) {
                    let _ = notify_events.send(Event::Update(update)).await;
                }
                Ok(())
            },
            agent_client_protocol::on_receive_notification!(),
        )
        .on_receive_request(
            async move |request: RequestPermissionRequest, responder, connection| {
                let id = next_id.fetch_add(1, Ordering::Relaxed);
                let (tx, rx) = tokio::sync::oneshot::channel();
                if let Ok(mut map) = permission_pending.lock() {
                    map.insert(id, tx);
                }
                let _ = permission_events
                    .send(Event::Permission(permission_from(id, request)))
                    .await;
                connection.spawn(async move {
                    let outcome = match rx.await {
                        Ok(Some(choice)) => RequestPermissionOutcome::Selected(
                            SelectedPermissionOutcome::new(choice),
                        ),
                        _ => RequestPermissionOutcome::Cancelled,
                    };
                    responder.respond(RequestPermissionResponse::new(outcome))
                })
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |request: ReadTextFileRequest, responder, _connection| match read_text(
                &request.path,
                request.line,
                request.limit,
            ) {
                Ok(content) => responder.respond(ReadTextFileResponse::new(content)),
                Err(message) => responder.respond_with_error(agent_client_protocol::Error::new(
                    ErrorCode::INVALID_PARAMS,
                    message,
                )),
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |request: WriteTextFileRequest, responder, _connection| match write_text(
                &write_root,
                &request.path,
                &request.content,
            ) {
                Ok(diff) => {
                    let _ = write_events.send(Event::FileWritten(diff)).await;
                    responder.respond(WriteTextFileResponse::new())
                }
                Err(message) => responder.respond_with_error(agent_client_protocol::Error::new(
                    ErrorCode::INVALID_PARAMS,
                    message,
                )),
            },
            agent_client_protocol::on_receive_request!(),
        )
        .connect_with(transport, async move |connection| {
            let capabilities = ClientCapabilities::new().fs(FileSystemCapabilities::new()
                .read_text_file(true)
                .write_text_file(true));
            let init = connection
                .send_request(
                    InitializeRequest::new(ProtocolVersion::V1)
                        .client_capabilities(capabilities)
                        .client_info(Implementation::new("forja", crate::version())),
                )
                .block_task()
                .await?;
            let methods: Vec<String> = init
                .auth_methods
                .iter()
                .map(|m| match m.description() {
                    Some(d) => format!("{}: {d}", m.name()),
                    None => m.name().to_owned(),
                })
                .collect();
            let agent = init
                .agent_info
                .as_ref()
                .map(|i| format!("{} {}", i.name, i.version));

            let session = match connection
                .send_request(NewSessionRequest::new(cwd.clone()))
                .block_task()
                .await
            {
                Ok(session) => session,
                Err(e) if e.code == ErrorCode::AUTH_REQUIRED => {
                    let _ = events.send(Event::AuthRequired { methods }).await;
                    return Ok(());
                }
                Err(e) => return Err(e),
            };
            let manual = manual_mode(session.modes.as_ref());
            let session_id = session.session_id;
            // Forja nunca aprueba permisos sola: si el agente empieza en un modo que
            // decide por su cuenta (p. ej. `auto` en Claude Code), se pasa al manual.
            if let Some(mode) = manual {
                let changed = connection
                    .send_request(SetSessionModeRequest::new(session_id.clone(), mode))
                    .block_task()
                    .await;
                if let Err(e) = changed {
                    let _ = events
                        .send(Event::Error(format!(
                            "no se pudo poner el agente en modo manual (pedir permiso siempre): {}",
                            e.message
                        )))
                        .await;
                    return Ok(());
                }
            }
            let _ = events.send(Event::Ready { agent }).await;

            while let Ok(command) = commands.recv().await {
                match command {
                    Command::Prompt(text) => {
                        let request = PromptRequest::new(
                            session_id.clone(),
                            vec![ContentBlock::Text(TextContent::new(text))],
                        );
                        let turn = connection.clone();
                        let turn_events = events.clone();
                        connection.spawn(async move {
                            let event = match turn.send_request(request).block_task().await {
                                Ok(response) => Event::TurnEnded(stop_reason(response.stop_reason)),
                                Err(e) if e.code == ErrorCode::AUTH_REQUIRED => {
                                    Event::AuthRequired {
                                        methods: Vec::new(),
                                    }
                                }
                                Err(e) => Event::Error(describe(&e)),
                            };
                            let _ = turn_events.send(event).await;
                            Ok(())
                        })?;
                    }
                    Command::Cancel => {
                        let closed: Vec<_> = pending
                            .lock()
                            .map(|mut map| map.drain().collect())
                            .unwrap_or_default();
                        for (id, tx) in closed {
                            let _ = tx.send(None);
                            let _ = events.send(Event::PermissionClosed(id)).await;
                        }
                        connection
                            .send_notification(CancelNotification::new(session_id.clone()))?;
                    }
                    Command::Answer { id, choice } => {
                        let tx = pending.lock().ok().and_then(|mut map| map.remove(&id));
                        if let Some(tx) = tx {
                            let _ = tx.send(choice);
                        }
                    }
                    Command::Shutdown => break,
                }
            }
            Ok(())
        })
        .await
}

fn permission_from(id: u64, request: RequestPermissionRequest) -> PermissionRequest {
    let patch = tool_patch_from_update(&request.tool_call.fields);
    let choices = request
        .options
        .into_iter()
        .map(|option| PermissionChoice {
            id: option.option_id.0.to_string(),
            name: option.name,
            kind: match option.kind {
                PermissionOptionKind::AllowOnce => ChoiceKind::AllowOnce,
                PermissionOptionKind::AllowAlways => ChoiceKind::AllowAlways,
                PermissionOptionKind::RejectAlways => ChoiceKind::RejectAlways,
                _ => ChoiceKind::RejectOnce,
            },
        })
        .collect();
    PermissionRequest {
        id,
        tool_id: request.tool_call.tool_call_id.0.to_string(),
        title: patch
            .title
            .unwrap_or_else(|| "El agente pide permiso".to_owned()),
        kind: patch.kind.unwrap_or(ToolKind::Other),
        diffs: patch.diffs.unwrap_or_default(),
        detail: patch.text.unwrap_or_default(),
        choices,
    }
}

fn stop_reason(reason: AcpStopReason) -> StopReason {
    match reason {
        AcpStopReason::MaxTokens => StopReason::MaxTokens,
        AcpStopReason::MaxTurnRequests => StopReason::MaxTurnRequests,
        AcpStopReason::Refusal => StopReason::Refusal,
        AcpStopReason::Cancelled => StopReason::Cancelled,
        _ => StopReason::EndTurn,
    }
}

fn block_text(block: &ContentBlock) -> String {
    match block {
        ContentBlock::Text(text) => text.text.clone(),
        ContentBlock::ResourceLink(link) => format!("[{}]", link.uri),
        ContentBlock::Image(_) => "[imagen]".to_owned(),
        _ => "[contenido]".to_owned(),
    }
}

fn tool_kind(kind: AcpToolKind) -> ToolKind {
    match kind {
        AcpToolKind::Read => ToolKind::Read,
        AcpToolKind::Edit => ToolKind::Edit,
        AcpToolKind::Delete => ToolKind::Delete,
        AcpToolKind::Move => ToolKind::Move,
        AcpToolKind::Search => ToolKind::Search,
        AcpToolKind::Execute => ToolKind::Execute,
        AcpToolKind::Think => ToolKind::Think,
        AcpToolKind::Fetch => ToolKind::Fetch,
        _ => ToolKind::Other,
    }
}

fn tool_status(status: ToolCallStatus) -> ToolStatus {
    match status {
        ToolCallStatus::InProgress => ToolStatus::InProgress,
        ToolCallStatus::Completed => ToolStatus::Completed,
        ToolCallStatus::Failed => ToolStatus::Failed,
        _ => ToolStatus::Pending,
    }
}

/// Texto y diffs de un contenido de herramienta.
fn split_content(content: &[ToolCallContent]) -> (String, Vec<FileDiff>) {
    let mut text = String::new();
    let mut diffs = Vec::new();
    for item in content {
        match item {
            ToolCallContent::Content(c) => {
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(&block_text(&c.content));
            }
            ToolCallContent::Diff(d) => diffs.push(FileDiff {
                path: d.path.clone(),
                old_text: d.old_text.clone(),
                new_text: d.new_text.clone(),
            }),
            _ => {}
        }
    }
    (text, diffs)
}

fn tool_patch_from_update(
    fields: &agent_client_protocol::v1::schema::ToolCallUpdateFields,
) -> ToolPatch {
    let (text, diffs) = match &fields.content {
        Some(content) => {
            let (text, diffs) = split_content(content);
            (Some(text), Some(diffs))
        }
        None => (None, None),
    };
    ToolPatch {
        title: fields.title.clone(),
        kind: fields.kind.map(tool_kind),
        status: fields.status.map(tool_status),
        text,
        diffs,
        locations: fields
            .locations
            .as_ref()
            .map(|l| l.iter().map(|l| l.path.clone()).collect()),
    }
}

/// Traduce una actualizacion ACP; `None` si Forja no la muestra.
fn translate(update: SessionUpdate) -> Option<Update> {
    Some(match update {
        SessionUpdate::AgentMessageChunk(chunk) => Update::AgentText(block_text(&chunk.content)),
        SessionUpdate::AgentThoughtChunk(chunk) => Update::Thought(block_text(&chunk.content)),
        SessionUpdate::UserMessageChunk(chunk) => Update::UserText(block_text(&chunk.content)),
        SessionUpdate::ToolCall(call) => {
            let (text, diffs) = split_content(&call.content);
            Update::ToolStarted {
                id: call.tool_call_id.0.to_string(),
                patch: ToolPatch {
                    title: Some(call.title),
                    kind: Some(tool_kind(call.kind)),
                    status: Some(tool_status(call.status)),
                    text: Some(text),
                    diffs: Some(diffs),
                    locations: Some(call.locations.into_iter().map(|l| l.path).collect()),
                },
            }
        }
        SessionUpdate::ToolCallUpdate(update) => Update::ToolUpdated {
            id: update.tool_call_id.0.to_string(),
            patch: tool_patch_from_update(&update.fields),
        },
        SessionUpdate::Plan(plan) => Update::Plan(
            plan.entries
                .into_iter()
                .map(|e| PlanItem {
                    content: e.content,
                    status: match e.status {
                        PlanEntryStatus::InProgress => PlanStatus::InProgress,
                        PlanEntryStatus::Completed => PlanStatus::Completed,
                        _ => PlanStatus::Pending,
                    },
                })
                .collect(),
        ),
        SessionUpdate::Notice(notice) => Update::Notice(match notice.description {
            Some(d) => format!("{}: {d}", notice.title),
            None => notice.title,
        }),
        _ => return None,
    })
}

/// Quita `.` y resuelve `..` sin tocar el disco.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

fn inside(root: &Path, path: &Path) -> bool {
    let path = normalize(path);
    if cfg!(windows) {
        let lower = |p: &Path| p.to_string_lossy().to_lowercase().replace('/', "\\");
        let (root, path) = (lower(root), lower(&path));
        path == root || path.starts_with(&format!("{}\\", root.trim_end_matches('\\')))
    } else {
        path.starts_with(root)
    }
}

/// Lee un archivo de texto; `line` empieza en 1 y `limit` cuenta lineas.
fn read_text(
    path: &Path,
    line: Option<u32>,
    limit: Option<u32>,
) -> std::result::Result<String, String> {
    if !path.is_absolute() {
        return Err(format!("la ruta debe ser absoluta: {}", path.display()));
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if line.is_none() && limit.is_none() {
        return Ok(text);
    }
    let skip = line.map_or(0, |l| l.saturating_sub(1) as usize);
    let take = limit.map_or(usize::MAX, |l| l as usize);
    let mut out = String::new();
    for piece in text.split_inclusive('\n').skip(skip).take(take) {
        out.push_str(piece);
    }
    Ok(out)
}

/// Escribe un archivo de texto dentro de `root` y devuelve el cambio.
fn write_text(root: &Path, path: &Path, content: &str) -> std::result::Result<FileDiff, String> {
    if !path.is_absolute() {
        return Err(format!("la ruta debe ser absoluta: {}", path.display()));
    }
    if !inside(root, path) {
        return Err(format!(
            "Forja solo deja escribir dentro de {}: {}",
            root.display(),
            path.display()
        ));
    }
    let fail = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let old_text = if path.exists() {
        let (mut doc, old) = crate::workspace::Document::open(path).map_err(|e| fail(&e))?;
        doc.save(content, true).map_err(|e| fail(&e))?;
        Some(old)
    } else {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| fail(&e))?;
        }
        std::fs::write(path, content).map_err(|e| fail(&e))?;
        None
    };
    Ok(FileDiff {
        path: path.to_owned(),
        old_text,
        new_text: content.replace("\r\n", "\n"),
    })
}

/// Modo que pide permiso siempre, si el agente empieza en otro y lo ofrece.
/// ACP no fija los nombres; `default` es el de Claude Code ("Manual").
fn manual_mode(modes: Option<&SessionModeState>) -> Option<&'static str> {
    const MANUAL: &str = "default";
    let modes = modes?;
    let offered = modes.available_modes.iter().any(|m| &*m.id.0 == MANUAL);
    (offered && &*modes.current_mode_id.0 != MANUAL).then_some(MANUAL)
}

#[cfg(test)]
mod tests;
