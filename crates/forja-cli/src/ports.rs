//! `forja ports`: puertos abiertos y cierre del proceso que los usa.

use clap::{Args, Subcommand};
use forja_core::ports::{self, KillOutcome, PortEntry};

use crate::util::{AnyResult, ask};

#[derive(Args)]
#[command(args_conflicts_with_subcommands = true)]
pub(crate) struct PortsArgs {
    #[command(subcommand)]
    command: Option<PortsCommand>,
    /// Muestra solo este puerto.
    #[arg(long)]
    port: Option<u16>,
    /// Incluye conexiones establecidas, no solo los puertos que escuchan.
    #[arg(long)]
    all: bool,
    /// Salida en JSON (para scripts y la UI).
    #[arg(long)]
    json: bool,
}

#[derive(Subcommand)]
enum PortsCommand {
    /// Cierra el proceso que escucha en un puerto (pide confirmacion).
    Kill {
        /// Puerto ocupado.
        port: u16,
        /// PID a cerrar cuando hay varios procesos en el puerto.
        #[arg(long)]
        pid: Option<u32>,
        /// No pide confirmacion.
        #[arg(long, short)]
        yes: bool,
        /// Termina de golpe (SIGKILL) en vez de pedir que cierre. En Windows siempre es asi.
        #[arg(long)]
        force: bool,
    },
}

pub(crate) fn ports(args: &PortsArgs) -> AnyResult<()> {
    match args.command {
        Some(PortsCommand::Kill {
            port,
            pid,
            yes,
            force,
        }) => kill(port, pid, yes, force),
        None => list(args.port, args.all, args.json),
    }
}

fn list(port: Option<u16>, all: bool, json: bool) -> AnyResult<()> {
    let entries: Vec<PortEntry> = ports::list(all)?
        .into_iter()
        .filter(|e| port.is_none_or(|p| e.port == p))
        .collect();
    if json {
        println!("{}", serde_json::to_string_pretty(&entries)?);
        return Ok(());
    }
    if entries.is_empty() {
        match port {
            Some(p) => println!("Nadie usa el puerto {p}."),
            None => println!("No hay puertos abiertos."),
        }
        return Ok(());
    }
    println!(
        "{:>6}  {:<5} {:<22} {:>7}  {:<24} RUTA",
        "PUERTO", "PROTO", "DIRECCION", "PID", "PROCESO"
    );
    for e in &entries {
        println!(
            "{:>6}  {:<5} {:<22} {:>7}  {:<24} {}",
            e.port,
            e.protocol.to_string(),
            e.address.to_string(),
            e.pid,
            e.process,
            e.exe
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default()
        );
    }
    Ok(())
}

fn kill(port: u16, pid: Option<u32>, yes: bool, force: bool) -> AnyResult<()> {
    let mut entries: Vec<PortEntry> = ports::list(false)?
        .into_iter()
        .filter(|e| e.port == port && pid.is_none_or(|p| e.pid == p))
        .collect();
    entries.dedup_by_key(|e| e.pid);
    let entry = match entries.as_slice() {
        [] => {
            return Err(match pid {
                Some(p) => format!("el proceso {p} no escucha en el puerto {port}"),
                None => format!("nadie escucha en el puerto {port}"),
            }
            .into());
        }
        [entry] => entry,
        many => {
            for e in many {
                println!("  PID {:>7}  {}", e.pid, e.process);
            }
            return Err(
                format!("hay varios procesos en el puerto {port}; elige uno con --pid").into(),
            );
        }
    };

    let exe = entry
        .exe
        .as_ref()
        .map(|p| format!(" ({})", p.display()))
        .unwrap_or_default();
    println!("Puerto {port}: {} (PID {}){exe}", entry.process, entry.pid);
    if cfg!(windows) || force {
        println!("Se terminara de golpe: no tendra ocasion de guardar nada.");
    }
    if !yes {
        let answer = ask(&format!(
            "¿Cerrar {} (PID {})? [s/N] ",
            entry.process, entry.pid
        ))?;
        if !matches!(
            answer.to_lowercase().as_str(),
            "s" | "si" | "sí" | "y" | "yes"
        ) {
            println!("No se cerro nada.");
            return Ok(());
        }
    }
    match ports::kill(entry, force)? {
        KillOutcome::Closed => {
            println!("Cerrado. El puerto {port} quedo libre.");
            Ok(())
        }
        KillOutcome::StillRunning => Err(format!(
            "{} (PID {}) sigue abierto; para terminarlo de golpe: forja ports kill {port} --pid {} --force",
            entry.process, entry.pid, entry.pid
        )
        .into()),
    }
}
