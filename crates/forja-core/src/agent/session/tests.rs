//! Pruebas de la sesion contra un agente ACP simulado en memoria (sin red ni login).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use agent_client_protocol::v1::schema::{
    ContentChunk, InitializeResponse, NewSessionResponse, PermissionOption, PromptResponse,
    SessionMode, SetSessionModeResponse, ToolCall, ToolCallUpdate, ToolCallUpdateFields,
};
use agent_client_protocol::{Agent, Channel};

use super::*;
use crate::agent::{Entry, Transcript};

const SESSION: &str = "s1";

fn text_of(request: &PromptRequest) -> String {
    request.prompt.iter().map(block_text).collect::<String>()
}

fn chunk(text: &str) -> SessionNotification {
    SessionNotification::new(
        SESSION,
        SessionUpdate::AgentMessageChunk(ContentChunk::new(ContentBlock::Text(TextContent::new(
            text,
        )))),
    )
}

fn options() -> Vec<PermissionOption> {
    vec![
        PermissionOption::new("si", "Permitir", PermissionOptionKind::AllowOnce),
        PermissionOption::new("no", "Rechazar", PermissionOptionKind::RejectOnce),
    ]
}

/// Agente simulado. Segun el texto del mensaje:
/// - `hola`: responde en dos fragmentos.
/// - `editar <nombre>`: pide permiso y, si se concede, escribe `<cwd>/<nombre>`.
/// - `escribir <ruta>`: intenta escribir en esa ruta absoluta y cuenta el resultado.
/// - `esperar`: pide permiso y termina con el resultado (sirve para cancelar).
/// - `modo`: responde con el modo actual (empieza en `auto`, como Claude Code).
async fn run_agent(channel: Channel, auth_required: bool) {
    let cwd = Arc::new(Mutex::new(PathBuf::new()));
    let session_cwd = cwd.clone();
    let mode = Arc::new(Mutex::new("auto".to_owned()));
    let set_mode = mode.clone();
    let _ = Agent
        .v1()
        .on_receive_request(
            async move |request: InitializeRequest, responder, _connection| {
                responder.respond(
                    InitializeResponse::new(request.protocol_version)
                        .agent_info(Implementation::new("simulado", "1.0")),
                )
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |request: NewSessionRequest, responder, _connection| {
                if auth_required {
                    return responder
                        .respond_with_error(agent_client_protocol::Error::auth_required());
                }
                *session_cwd.lock().unwrap() = request.cwd;
                let modes = SessionModeState::new(
                    "auto",
                    vec![
                        SessionMode::new("default", "Manual"),
                        SessionMode::new("auto", "Auto"),
                    ],
                );
                responder.respond(NewSessionResponse::new(SESSION).modes(modes))
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |request: SetSessionModeRequest, responder, _connection| {
                *set_mode.lock().unwrap() = request.mode_id.0.to_string();
                responder.respond(SetSessionModeResponse::new())
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |request: PromptRequest, responder, connection| {
                let text = text_of(&request);
                if text == "modo" {
                    let current = mode.lock().unwrap().clone();
                    connection.send_notification(chunk(&current))?;
                    return responder.respond(PromptResponse::new(AcpStopReason::EndTurn));
                }
                let cwd = cwd.lock().unwrap().clone();
                let agent = connection.clone();
                connection.spawn(async move {
                    let reason = script(&agent, &text, &cwd).await?;
                    responder.respond(PromptResponse::new(reason))
                })
            },
            agent_client_protocol::on_receive_request!(),
        )
        .connect_to(channel)
        .await;
}

async fn script(
    agent: &agent_client_protocol::v1::ConnectionTo<Client>,
    text: &str,
    cwd: &Path,
) -> std::result::Result<AcpStopReason, agent_client_protocol::Error> {
    if text == "hola" {
        agent.send_notification(chunk("Hola "))?;
        agent.send_notification(chunk("mundo"))?;
        return Ok(AcpStopReason::EndTurn);
    }
    if let Some(name) = text.strip_prefix("editar ") {
        agent.send_notification(SessionNotification::new(
            SESSION,
            SessionUpdate::ToolCall(
                ToolCall::new("t1", format!("Editar {name}"))
                    .kind(AcpToolKind::Edit)
                    .status(ToolCallStatus::Pending),
            ),
        ))?;
        let answer = agent
            .send_request(RequestPermissionRequest::new(
                SESSION,
                ToolCallUpdate::new(
                    "t1",
                    ToolCallUpdateFields::new()
                        .title(format!("Editar {name}"))
                        .kind(AcpToolKind::Edit),
                ),
                options(),
            ))
            .block_task()
            .await?;
        let allowed = matches!(
            &answer.outcome,
            RequestPermissionOutcome::Selected(s) if &*s.option_id.0 == "si"
        );
        let status = if allowed {
            agent
                .send_request(WriteTextFileRequest::new(
                    SESSION,
                    cwd.join(name),
                    "linea 1\nlinea 2\n",
                ))
                .block_task()
                .await?;
            ToolCallStatus::Completed
        } else {
            ToolCallStatus::Failed
        };
        agent.send_notification(SessionNotification::new(
            SESSION,
            SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
                "t1",
                ToolCallUpdateFields::new().status(status),
            )),
        ))?;
        return Ok(AcpStopReason::EndTurn);
    }
    if let Some(path) = text.strip_prefix("escribir ") {
        let result = agent
            .send_request(WriteTextFileRequest::new(SESSION, path, "x"))
            .block_task()
            .await;
        let report = match result {
            Ok(_) => "escrito".to_owned(),
            Err(e) => format!("rechazado: {}", e.message),
        };
        agent.send_notification(chunk(&report))?;
        return Ok(AcpStopReason::EndTurn);
    }
    if text == "esperar" {
        let answer = agent
            .send_request(RequestPermissionRequest::new(
                SESSION,
                ToolCallUpdate::new("t2", ToolCallUpdateFields::new().title("Ejecutar")),
                options(),
            ))
            .block_task()
            .await?;
        return Ok(match answer.outcome {
            RequestPermissionOutcome::Cancelled => AcpStopReason::Cancelled,
            _ => AcpStopReason::EndTurn,
        });
    }
    Ok(AcpStopReason::Refusal)
}

struct Harness {
    session: AgentSession,
    events: async_channel::Receiver<Event>,
    runtime: tokio::runtime::Runtime,
    dir: PathBuf,
}

impl Harness {
    fn start(name: &str, auth_required: bool) -> Self {
        let dir = std::env::temp_dir().join(format!("forja-acp-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (client_side, agent_side) = Channel::duplex();
        std::thread::spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(run_agent(agent_side, auth_required));
        });
        let session = AgentSession::spawn_with(client_side, dir.clone()).unwrap();
        let events = session.events();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        Self {
            session,
            events,
            runtime,
            dir,
        }
    }

    fn next(&self) -> Event {
        self.runtime
            .block_on(async {
                tokio::time::timeout(Duration::from_secs(10), self.events.recv()).await
            })
            .expect("el agente no respondio a tiempo")
            .expect("canal cerrado")
    }

    /// Eventos hasta el fin del turno (incluido), aplicando las actualizaciones.
    fn turn(&self, transcript: &mut Transcript) -> Vec<Event> {
        let mut seen = Vec::new();
        loop {
            let event = self.next();
            if let Event::Update(update) = &event {
                transcript.apply(update.clone());
            }
            let done = matches!(event, Event::TurnEnded(_) | Event::Error(_));
            seen.push(event);
            if done {
                return seen;
            }
        }
    }

    fn ready(&self) {
        let event = self.next();
        assert_eq!(
            event,
            Event::Ready {
                agent: Some("simulado 1.0".into())
            }
        );
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn conversacion_simple() {
    let h = Harness::start("hola", false);
    h.ready();
    let mut transcript = Transcript::new();
    transcript.push_user("hola");
    assert!(h.session.prompt("hola"));
    let events = h.turn(&mut transcript);
    assert_eq!(events.last(), Some(&Event::TurnEnded(StopReason::EndTurn)));
    assert_eq!(transcript.entries()[1], Entry::Agent("Hola mundo".into()));
}

#[test]
fn permiso_concedido_escribe_el_archivo() {
    let h = Harness::start("concedido", false);
    h.ready();
    let mut transcript = Transcript::new();
    assert!(h.session.prompt("editar nuevo.txt"));
    let mut written = None;
    loop {
        match h.next() {
            Event::Update(update) => transcript.apply(update),
            Event::Permission(request) => {
                assert_eq!(request.title, "Editar nuevo.txt");
                assert_eq!(request.kind, ToolKind::Edit);
                assert_eq!(request.choices.len(), 2);
                assert!(request.choices[0].kind.allows());
                h.session
                    .answer(request.id, Some(request.choices[0].id.clone()));
            }
            Event::FileWritten(diff) => written = Some(diff),
            Event::TurnEnded(reason) => {
                assert_eq!(reason, StopReason::EndTurn);
                break;
            }
            other => panic!("evento inesperado: {other:?}"),
        }
    }
    let path = h.dir.join("nuevo.txt");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "linea 1\nlinea 2\n"
    );
    let diff = written.expect("aviso de escritura");
    assert_eq!(diff.path, path);
    assert_eq!(diff.old_text, None);
    assert_eq!(transcript.tool("t1").unwrap().status, ToolStatus::Completed);
}

#[test]
fn permiso_rechazado_no_escribe() {
    let h = Harness::start("rechazado", false);
    h.ready();
    let mut transcript = Transcript::new();
    assert!(h.session.prompt("editar nada.txt"));
    loop {
        match h.next() {
            Event::Update(update) => transcript.apply(update),
            Event::Permission(request) => {
                let reject = request.choices.iter().find(|c| !c.kind.allows()).unwrap();
                h.session.answer(request.id, Some(reject.id.clone()));
            }
            Event::TurnEnded(_) => break,
            other => panic!("evento inesperado: {other:?}"),
        }
    }
    assert!(!h.dir.join("nada.txt").exists());
    assert_eq!(transcript.tool("t1").unwrap().status, ToolStatus::Failed);
}

#[test]
fn no_deja_escribir_fuera_de_la_carpeta() {
    let h = Harness::start("fuera", false);
    h.ready();
    let outside = std::env::temp_dir().join(format!("forja-fuera-{}.txt", std::process::id()));
    let mut transcript = Transcript::new();
    assert!(h.session.prompt(format!("escribir {}", outside.display())));
    h.turn(&mut transcript);
    assert!(!outside.exists());
    let Some(Entry::Agent(report)) = transcript.entries().last() else {
        panic!("sin respuesta del agente");
    };
    assert!(report.starts_with("rechazado"), "{report}");
}

#[test]
fn escribir_conserva_crlf_y_da_el_texto_anterior() {
    let h = Harness::start("crlf", false);
    h.ready();
    let path = h.dir.join("viejo.txt");
    std::fs::write(&path, "a\r\nb\r\n").unwrap();
    let mut transcript = Transcript::new();
    assert!(h.session.prompt("editar viejo.txt"));
    let mut written = None;
    loop {
        match h.next() {
            Event::Permission(request) => {
                h.session.answer(request.id, Some("si".into()));
            }
            Event::FileWritten(diff) => written = Some(diff),
            Event::TurnEnded(_) => break,
            Event::Update(update) => transcript.apply(update),
            other => panic!("evento inesperado: {other:?}"),
        }
    }
    assert_eq!(std::fs::read(&path).unwrap(), b"linea 1\r\nlinea 2\r\n");
    assert_eq!(written.unwrap().old_text.as_deref(), Some("a\nb\n"));
}

#[test]
fn cancelar_cierra_los_permisos_pendientes() {
    let h = Harness::start("cancelar", false);
    h.ready();
    assert!(h.session.prompt("esperar"));
    let Event::Permission(request) = h.next() else {
        panic!("se esperaba un permiso");
    };
    h.session.cancel();
    assert_eq!(h.next(), Event::PermissionClosed(request.id));
    assert_eq!(h.next(), Event::TurnEnded(StopReason::Cancelled));
}

#[test]
fn login_requerido() {
    let h = Harness::start("login", true);
    assert!(matches!(h.next(), Event::AuthRequired { .. }));
    assert_eq!(h.next(), Event::Closed);
    assert!(!h.session.prompt("hola"));
}

#[test]
fn rutas_dentro_y_fuera() {
    let root = normalize(Path::new("/repo/app"));
    assert!(inside(&root, Path::new("/repo/app/src/main.rs")));
    assert!(inside(&root, Path::new("/repo/app")));
    assert!(!inside(&root, Path::new("/repo/app-otro/x")));
    assert!(!inside(&root, Path::new("/repo/app/../secreto")));
    assert!(!inside(&root, Path::new("/etc/passwd")));
}

#[test]
fn leer_por_lineas() {
    let dir = std::env::temp_dir().join(format!("forja-leer-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("a.txt");
    std::fs::write(&path, "1\n2\n3\n4\n").unwrap();
    assert_eq!(read_text(&path, None, None).unwrap(), "1\n2\n3\n4\n");
    assert_eq!(read_text(&path, Some(2), Some(2)).unwrap(), "2\n3\n");
    assert_eq!(read_text(&path, Some(4), None).unwrap(), "4\n");
    assert!(read_text(Path::new("relativa.txt"), None, None).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn pasa_al_modo_manual_si_el_agente_empieza_en_auto() {
    let h = Harness::start("modo", false);
    h.ready();
    let mut transcript = Transcript::new();
    assert!(h.session.prompt("modo"));
    h.turn(&mut transcript);
    assert_eq!(transcript.entries(), [Entry::Agent("default".into())]);
}

#[test]
fn modo_manual_solo_si_hace_falta() {
    let modes = |current: &str, offered: &[&str]| {
        SessionModeState::new(
            current.to_owned(),
            offered
                .iter()
                .map(|id| SessionMode::new((*id).to_owned(), *id))
                .collect(),
        )
    };
    assert_eq!(manual_mode(None), None);
    assert_eq!(
        manual_mode(Some(&modes("auto", &["default", "auto"]))),
        Some("default")
    );
    assert_eq!(
        manual_mode(Some(&modes("default", &["default", "auto"]))),
        None
    );
    assert_eq!(manual_mode(Some(&modes("yolo", &["yolo"]))), None);
}
