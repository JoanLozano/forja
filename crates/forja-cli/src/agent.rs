//! `forja agent`: instala el adaptador ACP de Claude Code, muestra su estado y
//! manda mensajes sueltos al agente (para probarlo de punta a punta).

use std::io::IsTerminal as _;
use std::path::PathBuf;

use clap::Subcommand;
use forja_core::agent::{
    self, Adapter, AgentCommand as Launch, AgentConfig, AgentSession, ChoiceKind, Entry, Event,
    FileDiff, MIN_NODE_MAJOR, PACKAGE, PermissionRequest, StopReason, Transcript, Update,
};
use forja_core::toolchain::node::{self, Platform};
use serde_json::{Value, json};

use crate::toolchain::{node_installer, project_dir};
use crate::util::{AnyResult, ask};

#[derive(Subcommand)]
pub(crate) enum AgentCommand {
    /// Instala el adaptador ACP de Claude Code (y Node 22+ si hace falta).
    Install {
        /// No pregunta antes de descargar.
        #[arg(long)]
        yes: bool,
    },
    /// Muestra si el agente esta listo para usarse.
    Status {
        /// Salida en JSON (para scripts y la UI).
        #[arg(long)]
        json: bool,
    },
    /// Inicia sesion en Claude con el CLI que trae el adaptador (abre el navegador).
    Login {
        /// Cuenta de la consola de Anthropic (API) en vez de la suscripcion de Claude.
        #[arg(long)]
        console: bool,
    },
    /// Manda un mensaje al agente en un repo y muestra la respuesta.
    Prompt {
        /// Mensaje.
        text: String,
        /// Carpeta del repo (por defecto, la actual).
        #[arg(long)]
        dir: Option<PathBuf>,
        /// Salida en JSON al terminar (conversacion, archivos escritos y motivo de fin).
        #[arg(long)]
        json: bool,
    },
}

pub(crate) async fn agent_cmd(cmd: AgentCommand) -> AnyResult<()> {
    tokio::task::spawn_blocking(move || agent_blocking(cmd).map_err(|e| e.to_string()))
        .await?
        .map_err(Into::into)
}

fn agent_blocking(cmd: AgentCommand) -> AnyResult<()> {
    match cmd {
        AgentCommand::Install { yes } => install(yes),
        AgentCommand::Status { json } => status(json),
        AgentCommand::Login { console } => login(console),
        AgentCommand::Prompt { text, dir, json } => prompt(&text, dir, json),
    }
}

fn config() -> AnyResult<AgentConfig> {
    Ok(AgentConfig::load(&AgentConfig::default_path()?)?)
}

fn install(yes: bool) -> AnyResult<()> {
    let adapter = Adapter::at_default_root()?;
    let node_root = node::default_root()?;
    let platform = Platform::current()?;
    let node = agent::find_node(&node_root, platform)?;
    if adapter.is_installed() && node.is_some() {
        println!(
            "El adaptador {PACKAGE}@{} ya esta instalado en {}",
            agent::VERSION,
            adapter.dir().display()
        );
        return Ok(());
    }
    if !yes {
        if !std::io::stdin().is_terminal() {
            return Err("la instalacion descarga software: confirma con --yes".into());
        }
        println!("Se va a instalar, a nivel de usuario (nunca dentro de un repo):");
        if node.is_none() {
            println!(
                "  - Node LTS (>= {MIN_NODE_MAJOR}) en {}",
                node_root.display()
            );
        }
        println!(
            "  - {PACKAGE}@{} con su CLI de Claude en {}",
            agent::VERSION,
            adapter.dir().display()
        );
        let answer = ask("¿Continuar? [s/N] ")?;
        if !matches!(
            answer.to_lowercase().as_str(),
            "s" | "si" | "sí" | "y" | "yes"
        ) {
            println!("Cancelado.");
            return Ok(());
        }
    }
    let node = if let Some(node) = node {
        node
    } else {
        println!("Instalando Node LTS...");
        agent::ensure_node(&node_installer()?, &node_root, platform)?
    };
    println!(
        "Instalando {PACKAGE}@{} con Node {}...",
        agent::VERSION,
        node.version
    );
    adapter.install(&node)?;
    println!("Listo: {}", adapter.dir().display());
    Ok(())
}

fn status(as_json: bool) -> AnyResult<()> {
    let config = config()?;
    let adapter = Adapter::at_default_root()?;
    let node = agent::find_node(&node::default_root()?, Platform::current()?)?;
    let launch = Launch::resolve(&config, &adapter, node.as_ref());
    if as_json {
        let value = json!({
            "custom_command": config.command,
            "adapter": {
                "package": PACKAGE,
                "version": agent::VERSION,
                "installed": adapter.is_installed(),
                "dir": adapter.dir(),
            },
            "node": node.as_ref().map(|n| n.version.to_string()),
            "ready": launch.is_ok(),
            "problem": launch.as_ref().err().map(ToString::to_string),
        });
        println!("{}", serde_json::to_string_pretty(&value)?);
        return Ok(());
    }
    if let Some(command) = &config.command {
        println!("Comando propio:  {command}");
    }
    println!(
        "Adaptador:       {PACKAGE}@{} ({})",
        agent::VERSION,
        if adapter.is_installed() {
            "instalado"
        } else {
            "no instalado"
        }
    );
    println!(
        "Node:            {}",
        node.as_ref().map_or_else(
            || format!("ninguno >= {MIN_NODE_MAJOR}"),
            |n| n.version.to_string()
        )
    );
    match launch {
        Ok(_) => println!("Estado:          listo"),
        Err(e) => println!("Estado:          {e}"),
    }
    Ok(())
}

fn login(console: bool) -> AnyResult<()> {
    let adapter = Adapter::at_default_root()?;
    let node = agent::find_node(&node::default_root()?, Platform::current()?)?;
    let command = Launch::login(&config()?, &adapter, node.as_ref(), console)?;
    let status = std::process::Command::new(&command.program)
        .args(&command.args)
        .envs(command.env.iter().map(|(k, v)| (k, v)))
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("el login termino con {status}").into())
    }
}

fn prompt(text: &str, dir: Option<PathBuf>, as_json: bool) -> AnyResult<()> {
    let config = config()?;
    let adapter = Adapter::at_default_root()?;
    let node = agent::find_node(&node::default_root()?, Platform::current()?)?;
    let launch = Launch::resolve(&config, &adapter, node.as_ref())?;
    let cwd = project_dir(dir)?;
    let interactive = std::io::stdin().is_terminal() && !as_json;

    let session = AgentSession::spawn(&launch, cwd)?;
    let events = session.events();
    let mut transcript = Transcript::new();
    let mut written: Vec<FileDiff> = Vec::new();
    let mut sent = false;
    let mut stop = None;
    while let Ok(event) = events.recv_blocking() {
        match event {
            Event::Ready { agent } => {
                if !as_json && let Some(agent) = agent {
                    eprintln!("[{agent}]");
                }
                transcript.push_user(text);
                sent = session.prompt(text);
            }
            Event::Update(update) => {
                if !as_json {
                    print_update(&update, &transcript);
                }
                transcript.apply(update);
            }
            Event::Permission(request) => {
                let choice = decide(&request, interactive)?;
                session.answer(request.id, choice);
            }
            Event::PermissionClosed(_) => {}
            Event::FileWritten(diff) => {
                if !as_json {
                    eprintln!("\n[escrito] {}", diff.path.display());
                }
                written.push(diff);
            }
            Event::TurnEnded(reason) => {
                stop = Some(reason);
                break;
            }
            Event::AuthRequired { methods } => {
                if !as_json {
                    println!();
                }
                let mut message =
                    "el agente pide iniciar sesion en Claude: ejecuta `forja agent login`"
                        .to_owned();
                for method in methods {
                    message.push_str("\n  - ");
                    message.push_str(&method);
                }
                return Err(message.into());
            }
            Event::Error(message) => {
                if !as_json {
                    println!();
                }
                return Err(format!("agente: {message}").into());
            }
            Event::Closed => break,
        }
    }
    drop(session);
    if !sent {
        return Err("el agente se cerro antes de abrir la sesion".into());
    }
    if as_json {
        let value = json!({
            "stop_reason": stop.map(StopReason::label),
            "entries": transcript.entries().iter().map(entry_json).collect::<Vec<_>>(),
            "files_written": written.iter().map(|d| json!({
                "path": d.path,
                "created": d.old_text.is_none(),
            })).collect::<Vec<_>>(),
        });
        println!("{}", serde_json::to_string_pretty(&value)?);
    } else {
        println!();
        eprintln!("[{}]", stop.map_or("conexion cerrada", StopReason::label));
    }
    Ok(())
}

fn print_update(update: &Update, transcript: &Transcript) {
    use std::io::Write as _;
    match update {
        Update::AgentText(text) => {
            print!("{text}");
            let _ = std::io::stdout().flush();
        }
        Update::ToolStarted { id, patch } => {
            let title = patch.title.as_deref().unwrap_or(id);
            let kind = patch.kind.map_or("Herramienta", |k| k.label());
            eprintln!("\n[{kind}] {title}");
        }
        Update::ToolUpdated { id, patch } => {
            if let Some(status) = patch.status {
                let title = transcript
                    .tool(id)
                    .map_or(id.as_str(), |t| t.title.as_str());
                eprintln!("[{}] {title}", status.label());
            }
        }
        Update::Notice(text) => eprintln!("\n[aviso] {text}"),
        Update::Thought(_) | Update::UserText(_) | Update::Plan(_) => {}
    }
}

/// Pregunta al usuario por un permiso; sin terminal, lo rechaza.
fn decide(request: &PermissionRequest, interactive: bool) -> AnyResult<Option<String>> {
    let reject = || {
        request
            .choices
            .iter()
            .find(|c| c.kind == ChoiceKind::RejectOnce)
            .or_else(|| request.choices.iter().find(|c| !c.kind.allows()))
            .map(|c| c.id.clone())
    };
    if !interactive {
        eprintln!(
            "\n[permiso rechazado: no hay terminal para preguntar] {}",
            request.title
        );
        return Ok(reject());
    }
    eprintln!("\nEl agente pide permiso: {}", request.title);
    if !request.detail.is_empty() {
        eprintln!("  {}", request.detail.replace('\n', "\n  "));
    }
    for diff in &request.diffs {
        let verb = if diff.old_text.is_some() {
            "modifica"
        } else {
            "crea"
        };
        eprintln!("  {verb} {}", diff.path.display());
    }
    for (i, choice) in request.choices.iter().enumerate() {
        eprintln!("  {}) {}", i + 1, choice.name);
    }
    let answer = ask("Elige una opcion (Enter = rechazar): ")?;
    Ok(answer
        .parse::<usize>()
        .ok()
        .and_then(|n| request.choices.get(n.wrapping_sub(1)))
        .map(|c| c.id.clone())
        .or_else(reject))
}

fn entry_json(entry: &Entry) -> Value {
    match entry {
        Entry::User(text) => json!({ "type": "user", "text": text }),
        Entry::Agent(text) => json!({ "type": "agent", "text": text }),
        Entry::Thought(text) => json!({ "type": "thought", "text": text }),
        Entry::Notice(text) => json!({ "type": "notice", "text": text }),
        Entry::Plan(items) => json!({
            "type": "plan",
            "items": items.iter().map(|i| i.content.clone()).collect::<Vec<_>>(),
        }),
        Entry::Tool(tool) => json!({
            "type": "tool",
            "title": tool.title,
            "kind": tool.kind.label(),
            "status": tool.status.label(),
            "files": tool.diffs.iter().map(|d| d.path.clone()).collect::<Vec<_>>(),
        }),
    }
}
