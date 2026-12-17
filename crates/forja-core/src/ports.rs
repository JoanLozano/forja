//! Procesos que tienen puertos abiertos, y como cerrarlos.
//!
//! `list` lee los sockets del sistema (por defecto, solo los que escuchan).
//! `kill` cierra el proceso de una entrada despues de comprobar que sigue siendo el
//! mismo proceso con el mismo puerto: un PID puede reutilizarse entre que se lista
//! y que el usuario confirma.

use std::collections::{HashMap, HashSet};
use std::net::IpAddr;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use listeners::{Protocol as LProtocol, SocketState};
use sysinfo::{Pid, ProcessRefreshKind, ProcessStatus, ProcessesToUpdate, Signal, System};

/// Cuanto se espera a que un proceso termine despues de pedirle que cierre.
const EXIT_TIMEOUT: Duration = Duration::from_secs(3);

/// Protocolo de un socket.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    /// TCP.
    Tcp,
    /// UDP.
    Udp,
}

impl std::fmt::Display for Protocol {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Tcp => "TCP",
            Self::Udp => "UDP",
        })
    }
}

/// Un puerto abierto por un proceso.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PortEntry {
    /// Protocolo del socket.
    pub protocol: Protocol,
    /// Direccion local.
    pub address: IpAddr,
    /// Puerto local.
    pub port: u16,
    /// `true` si escucha (TCP en LISTEN o UDP enlazado).
    pub listening: bool,
    /// PID del proceso.
    pub pid: u32,
    /// Nombre del proceso.
    pub process: String,
    /// Ruta del ejecutable, si el sistema la da.
    pub exe: Option<PathBuf>,
    /// Arranque del proceso (segundos desde la epoca), para detectar PIDs reutilizados.
    pub started: u64,
}

/// Resultado de cerrar un proceso.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KillOutcome {
    /// El proceso termino.
    Closed,
    /// Se le pidio cerrar, pero sigue vivo pasados unos segundos (se puede forzar).
    StillRunning,
}

/// Errores del gestor de puertos.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// No se pudo leer la lista de sockets del sistema.
    #[error("no se pudieron leer los puertos abiertos: {0}")]
    List(String),
    /// El proceso no se debe cerrar desde Forja.
    #[error("no se puede cerrar el proceso {pid}: {reason}")]
    Protected {
        /// PID del proceso.
        pid: u32,
        /// Por que esta protegido.
        reason: &'static str,
    },
    /// El proceso ya no tiene ese puerto o es otro proceso con el mismo PID.
    #[error("el puerto {port} ya no lo usa el proceso {pid}; vuelve a listar")]
    Changed {
        /// Puerto de la entrada.
        port: u16,
        /// PID de la entrada.
        pid: u32,
    },
    /// El sistema no dejo cerrar el proceso (de otro usuario o requiere administrador).
    #[error("sin permiso para cerrar el proceso {pid} ({process}); puede requerir administrador")]
    Denied {
        /// PID del proceso.
        pid: u32,
        /// Nombre del proceso.
        process: String,
    },
}

/// Lista los puertos abiertos, ordenados por puerto, protocolo y PID.
///
/// Con `all = false` solo devuelve los que escuchan; con `true`, tambien las
/// conexiones establecidas y en cierre.
///
/// # Errors
///
/// Si el sistema no deja leer la tabla de sockets.
pub fn list(all: bool) -> Result<Vec<PortEntry>, Error> {
    let sockets = listeners::get_all().map_err(|e| Error::List(e.to_string()))?;
    let pids: HashSet<u32> = sockets.iter().map(|s| s.process.pid).collect();
    let started = start_times(&pids);

    let mut entries: Vec<PortEntry> = sockets
        .into_iter()
        .filter_map(|s| {
            let protocol = match s.protocol {
                LProtocol::TCP => Protocol::Tcp,
                LProtocol::UDP => Protocol::Udp,
            };
            let listening = protocol == Protocol::Udp || s.state == SocketState::Listen;
            if !all && !listening {
                return None;
            }
            Some(PortEntry {
                protocol,
                address: s.socket.ip(),
                port: s.socket.port(),
                listening,
                pid: s.process.pid,
                exe: (!s.process.path.is_empty()).then(|| PathBuf::from(&s.process.path)),
                process: s.process.name,
                started: started.get(&s.process.pid).copied().unwrap_or(0),
            })
        })
        .collect();
    entries.sort_by(|a, b| {
        (a.port, a.protocol, a.pid, a.address).cmp(&(b.port, b.protocol, b.pid, b.address))
    });
    entries.dedup();
    Ok(entries)
}

/// Cierra el proceso de `entry`.
///
/// En Unix manda SIGTERM (o SIGKILL con `force`). En Windows no hay un cierre amable
/// fiable para procesos de consola, asi que siempre se termina de golpe.
///
/// # Errors
///
/// Si el proceso esta protegido (sistema, el propio Forja o sus padres), si ya no es
/// el mismo proceso con ese puerto, o si el sistema no da permiso.
pub fn kill(entry: &PortEntry, force: bool) -> Result<KillOutcome, Error> {
    let mut system = System::new();
    check_not_protected(entry.pid, &mut system)?;

    // Sigue siendo el mismo proceso con el mismo puerto?
    let still_there = list(true)?
        .into_iter()
        .any(|e| e.pid == entry.pid && e.port == entry.port && e.protocol == entry.protocol);
    let pid = Pid::from_u32(entry.pid);
    refresh(&mut system, pid);
    let Some(process) = system.process(pid).filter(|_| still_there) else {
        return Err(Error::Changed {
            port: entry.port,
            pid: entry.pid,
        });
    };
    if entry.started != 0 && process.start_time() != entry.started {
        return Err(Error::Changed {
            port: entry.port,
            pid: entry.pid,
        });
    }

    let signal = if force || cfg!(windows) {
        Signal::Kill
    } else {
        Signal::Term
    };
    if process.kill_with(signal) != Some(true) {
        return Err(Error::Denied {
            pid: entry.pid,
            process: entry.process.clone(),
        });
    }

    let deadline = Instant::now() + EXIT_TIMEOUT;
    while Instant::now() < deadline {
        refresh(&mut system, pid);
        match system.process(pid) {
            None => return Ok(KillOutcome::Closed),
            Some(p) if matches!(p.status(), ProcessStatus::Zombie | ProcessStatus::Dead) => {
                return Ok(KillOutcome::Closed);
            }
            Some(_) => thread::sleep(Duration::from_millis(100)),
        }
    }
    Ok(KillOutcome::StillRunning)
}

/// Rechaza el sistema, el propio proceso y sus padres (cerrar el shell o el editor
/// que lanzo Forja lo cerraria a el tambien).
fn check_not_protected(pid: u32, system: &mut System) -> Result<(), Error> {
    let reason = match pid {
        0 => Some("es el proceso inactivo del sistema"),
        4 if cfg!(windows) => Some("es el sistema"),
        1 if cfg!(unix) => Some("es el proceso init del sistema"),
        _ => None,
    };
    if let Some(reason) = reason {
        return Err(Error::Protected { pid, reason });
    }

    let mut current = Some(Pid::from_u32(std::process::id()));
    let mut seen = HashSet::new();
    let mut own = true;
    while let Some(ancestor) = current {
        if !seen.insert(ancestor) {
            break;
        }
        if ancestor.as_u32() == pid {
            let reason = if own {
                "es el propio Forja"
            } else {
                "es un proceso padre de Forja"
            };
            return Err(Error::Protected { pid, reason });
        }
        refresh(system, ancestor);
        current = system.process(ancestor).and_then(sysinfo::Process::parent);
        own = false;
    }
    Ok(())
}

fn refresh(system: &mut System, pid: Pid) {
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing(),
    );
}

fn start_times(pids: &HashSet<u32>) -> HashMap<u32, u64> {
    let pids: Vec<Pid> = pids.iter().map(|&p| Pid::from_u32(p)).collect();
    let mut system = System::new();
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&pids),
        true,
        ProcessRefreshKind::nothing(),
    );
    system
        .processes()
        .iter()
        .map(|(pid, p)| (pid.as_u32(), p.start_time()))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::process::{Command, Stdio};

    use super::*;

    const HELPER_ENV: &str = "FORJA_PORTS_HELPER";

    /// No es un test: es el proceso hijo que `kill_closes_a_child_that_listens`
    /// lanza para tener algo que cerrar.
    #[test]
    #[ignore = "lo lanza otro test como proceso hijo"]
    fn helper_listen() {
        if std::env::var_os(HELPER_ENV).is_none() {
            return;
        }
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut out = std::io::stdout();
        writeln!(out, "PORT={}", listener.local_addr().unwrap().port()).unwrap();
        out.flush().unwrap();
        thread::sleep(Duration::from_secs(60));
    }

    fn find(entries: &[PortEntry], port: u16, pid: u32) -> Option<&PortEntry> {
        entries.iter().find(|e| e.port == port && e.pid == pid)
    }

    #[test]
    fn lists_its_own_listener() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let entries = list(false).unwrap();
        let entry = find(&entries, port, std::process::id()).expect("no aparece el puerto");
        assert_eq!(entry.protocol, Protocol::Tcp);
        assert!(entry.listening);
        assert!(entry.started > 0);
        assert!(entries.iter().all(|e| e.listening));
    }

    #[test]
    fn refuses_to_kill_itself_and_the_system() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let entries = list(false).unwrap();
        let own = find(&entries, port, std::process::id()).unwrap().clone();
        assert!(matches!(kill(&own, false), Err(Error::Protected { .. })));
        let system = PortEntry { pid: 0, ..own };
        assert!(matches!(kill(&system, true), Err(Error::Protected { .. })));
    }

    #[test]
    fn kill_closes_a_child_that_listens() {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "ports::tests::helper_listen",
                "--ignored",
                "--nocapture",
            ])
            .env(HELPER_ENV, "1")
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let port: u16 = BufReader::new(stdout)
            .lines()
            .map_while(Result::ok)
            .find_map(|line| line.strip_prefix("PORT=").map(|p| p.parse().unwrap()))
            .expect("el hijo no dio su puerto");

        let entries = list(false).unwrap();
        let entry = find(&entries, port, child.id())
            .expect("no aparece el hijo")
            .clone();

        // Una entrada con otra hora de arranque es otro proceso: no se toca.
        let stale = PortEntry {
            started: entry.started + 1,
            ..entry.clone()
        };
        assert!(matches!(kill(&stale, false), Err(Error::Changed { .. })));

        assert_eq!(kill(&entry, false).unwrap(), KillOutcome::Closed);
        child.wait().unwrap();
        assert!(find(&list(false).unwrap(), port, entry.pid).is_none());
    }
}
