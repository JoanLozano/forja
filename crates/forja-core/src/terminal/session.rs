//! Sesion de terminal: un shell en un PTY y el emulador VT que interpreta su salida.

use std::borrow::Cow;
use std::collections::HashMap;
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::tty;

use super::keys::{self, Key, Mods};
use super::snapshot::{self, Snapshot};

/// Lineas de historial que guarda la terminal.
pub const SCROLLBACK_LINES: usize = 10_000;

/// Errores al lanzar la terminal.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// No se pudo crear el PTY o lanzar el shell.
    #[error("no se pudo lanzar el shell {shell}: {source}")]
    Spawn {
        /// Programa que se intento lanzar.
        shell: String,
        /// Error de origen.
        #[source]
        source: std::io::Error,
    },
}

/// Como lanzar el shell.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Programa y argumentos; `None` usa el shell por defecto del sistema.
    pub shell: Option<(String, Vec<String>)>,
    /// Carpeta inicial.
    pub cwd: Option<PathBuf>,
    /// Carpeta que se antepone al `PATH` solo de este proceso (los shims).
    pub path_prefix: Option<PathBuf>,
    /// Columnas iniciales.
    pub cols: u16,
    /// Filas iniciales.
    pub rows: u16,
}

/// Tamano de la rejilla para `alacritty_terminal`.
#[derive(Debug, Clone, Copy)]
struct GridSize {
    cols: usize,
    rows: usize,
}

impl Dimensions for GridSize {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

fn window_size(cols: u16, rows: u16) -> WindowSize {
    WindowSize {
        num_lines: rows,
        num_cols: cols,
        cell_width: 1,
        cell_height: 1,
    }
}

/// Recibe los eventos del hilo del PTY.
#[derive(Clone)]
struct Listener {
    notify: Arc<dyn Fn() + Send + Sync>,
    exited: Arc<AtomicBool>,
    /// Canal al PTY, para responder a consultas del programa (posicion del cursor...).
    sender: Arc<OnceLock<EventLoopSender>>,
}

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        match event {
            Event::Wakeup => (self.notify)(),
            Event::ChildExit(_) | Event::Exit => {
                self.exited.store(true, Ordering::SeqCst);
                (self.notify)();
            }
            Event::PtyWrite(text) => {
                if let Some(sender) = self.sender.get() {
                    let _ = sender.send(Msg::Input(Cow::Owned(text.into_bytes())));
                }
            }
            _ => {}
        }
    }
}

/// Shell en marcha dentro de un PTY.
pub struct Session {
    term: Arc<FairMutex<Term<Listener>>>,
    sender: EventLoopSender,
    exited: Arc<AtomicBool>,
    cols: u16,
    rows: u16,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("cols", &self.cols)
            .field("rows", &self.rows)
            .field("exited", &self.has_exited())
            .finish_non_exhaustive()
    }
}

impl Session {
    /// Lanza el shell. `notify` se llama desde otro hilo cada vez que hay salida
    /// nueva o el proceso termina; debe ser barato (por ejemplo, avisar a la UI).
    ///
    /// # Errors
    ///
    /// [`Error::Spawn`] si no se pudo crear el PTY o lanzar el shell.
    pub fn spawn(
        options: &Options,
        notify: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, Error> {
        let cols = options.cols.max(2);
        let rows = options.rows.max(1);
        let (program, args) = options.shell.clone().unwrap_or_else(default_shell);

        let mut env = HashMap::new();
        if let Some(prefix) = &options.path_prefix
            && let Some(path) = prefixed_path(prefix)
        {
            env.insert("PATH".to_owned(), path);
        }
        env.insert("TERM".to_owned(), "xterm-256color".to_owned());
        env.insert("COLORTERM".to_owned(), "truecolor".to_owned());

        let pty_options = tty::Options {
            shell: Some(tty::Shell::new(program.clone(), args)),
            working_directory: options.cwd.clone(),
            drain_on_exit: true,
            env,
            #[cfg(windows)]
            escape_args: true,
        };
        let spawn_err = |source| Error::Spawn {
            shell: program.clone(),
            source,
        };
        let pty = tty::new(&pty_options, window_size(cols, rows), 0).map_err(spawn_err)?;

        let exited = Arc::new(AtomicBool::new(false));
        let listener = Listener {
            notify: Arc::new(notify),
            exited: Arc::clone(&exited),
            sender: Arc::new(OnceLock::new()),
        };
        let config = Config {
            scrolling_history: SCROLLBACK_LINES,
            ..Config::default()
        };
        let size = GridSize {
            cols: usize::from(cols),
            rows: usize::from(rows),
        };
        let term = Arc::new(FairMutex::new(Term::new(config, &size, listener.clone())));
        let event_loop = EventLoop::new(Arc::clone(&term), listener.clone(), pty, true, false)
            .map_err(spawn_err)?;
        let sender = event_loop.channel();
        let _ = listener.sender.set(event_loop.channel());
        event_loop.spawn();

        Ok(Self {
            term,
            sender,
            exited,
            cols,
            rows,
        })
    }

    /// Envia bytes al shell tal cual.
    pub fn write(&self, bytes: impl Into<Cow<'static, [u8]>>) {
        let _ = self.sender.send(Msg::Input(bytes.into()));
    }

    /// Envia una tecla. Devuelve `false` si la tecla no produce nada.
    /// Escribir hace volver la vista al final del historial.
    #[must_use = "false si la tecla no envio nada"]
    pub fn key(&self, key: &Key, mods: Mods) -> bool {
        let app_cursor = self.term.lock().mode().contains(TermMode::APP_CURSOR);
        let Some(bytes) = keys::encode(key, mods, app_cursor) else {
            return false;
        };
        self.scroll_to_bottom();
        self.write(bytes);
        true
    }

    /// Pega texto; si el programa lo pide, lo envuelve como pegado entre corchetes
    /// para que no ejecute lineas sueltas.
    pub fn paste(&self, text: &str) {
        let bracketed = self.term.lock().mode().contains(TermMode::BRACKETED_PASTE);
        let text = text.replace("\r\n", "\r").replace('\n', "\r");
        let bytes = if bracketed {
            let clean = text.replace('\x1b', "");
            format!("\x1b[200~{clean}\x1b[201~")
        } else {
            text
        };
        self.scroll_to_bottom();
        self.write(bytes.into_bytes());
    }

    /// Cambia el tamano en columnas y filas.
    pub fn resize(&mut self, cols: u16, rows: u16) {
        let (cols, rows) = (cols.max(2), rows.max(1));
        if (cols, rows) == (self.cols, self.rows) {
            return;
        }
        self.cols = cols;
        self.rows = rows;
        let _ = self.sender.send(Msg::Resize(window_size(cols, rows)));
        self.term.lock().resize(GridSize {
            cols: usize::from(cols),
            rows: usize::from(rows),
        });
    }

    /// Mueve la vista `lines` lineas: positivo hacia el historial, negativo hacia abajo.
    pub fn scroll(&self, lines: i32) {
        self.term.lock().scroll_display(Scroll::Delta(lines));
    }

    /// Vuelve la vista al final.
    pub fn scroll_to_bottom(&self) {
        self.term.lock().scroll_display(Scroll::Bottom);
    }

    /// Foto de lo visible.
    #[must_use]
    pub fn snapshot(&self) -> Snapshot {
        snapshot::build(&self.term.lock())
    }

    /// Si el shell termino.
    #[must_use]
    pub fn has_exited(&self) -> bool {
        self.exited.load(Ordering::SeqCst)
    }

    /// Columnas y filas actuales.
    #[must_use]
    pub fn size(&self) -> (u16, u16) {
        (self.cols, self.rows)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.sender.send(Msg::Shutdown);
    }
}

/// Shell por defecto: `pwsh` o `powershell` en Windows, `$SHELL` o `/bin/sh` en Unix.
fn default_shell() -> (String, Vec<String>) {
    if cfg!(windows) {
        let program = if find_in_path("pwsh.exe").is_some() {
            "pwsh.exe"
        } else {
            "powershell.exe"
        };
        (program.to_owned(), vec!["-NoLogo".to_owned()])
    } else {
        let shell = std::env::var("SHELL")
            .ok()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "/bin/sh".to_owned());
        (shell, Vec::new())
    }
}

fn find_in_path(program: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(program))
        .find(|candidate| candidate.is_file())
}

/// `PATH` del proceso con `prefix` delante (si no estaba ya el primero).
fn prefixed_path(prefix: &std::path::Path) -> Option<String> {
    let current = std::env::var_os("PATH").unwrap_or_default();
    let mut dirs: Vec<PathBuf> = vec![prefix.to_path_buf()];
    dirs.extend(std::env::split_paths(&current).filter(|d| d != prefix));
    let joined: OsString = std::env::join_paths(dirs).ok()?;
    joined.into_string().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::vte::ansi::Processor;
    use std::time::{Duration, Instant};

    use super::super::snapshot::TermColor;

    fn feed(bytes: &[u8]) -> Snapshot {
        let size = GridSize { cols: 20, rows: 3 };
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, bytes);
        snapshot::build(&term)
    }

    #[test]
    fn snapshot_groups_runs_by_style() {
        let snap = feed(b"ok \x1b[31mrojo\x1b[0m\r\n\x1b[1;7mX");
        assert_eq!(snap.line_text(0), "ok rojo");
        let red = snap.lines[0].iter().find(|r| r.text == "rojo").unwrap();
        assert_eq!(red.fg, TermColor::Ansi(1));
        // Inverso: el fondo pasa a ser el color de texto por defecto.
        let inverse = &snap.lines[1][0];
        assert_eq!(inverse.text, "X");
        assert!(inverse.bold);
        assert_eq!(snap.cursor, Some(snapshot::CursorPos { row: 1, col: 1 }));
        assert_eq!((snap.cols, snap.rows), (20, 3));
    }

    #[test]
    fn snapshot_handles_wide_chars_and_truecolor() {
        let snap = feed("añ界x\x1b[38;2;1;2;3mz".as_bytes());
        assert_eq!(snap.line_text(0), "añ界xz");
        let z = snap.lines[0]
            .iter()
            .find(|r| r.text.starts_with('z'))
            .unwrap();
        assert_eq!(z.fg, TermColor::Rgb(1, 2, 3));
    }

    #[test]
    fn prefixed_path_puts_prefix_first_once() {
        let prefix = std::env::temp_dir().join("forja-shims-test");
        let path = prefixed_path(&prefix).unwrap();
        let dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
        assert_eq!(dirs[0], prefix);
        assert_eq!(dirs.iter().filter(|d| **d == prefix).count(), 1);
    }

    fn wait_for(session: &Session, what: impl Fn(&Snapshot) -> bool) -> Snapshot {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let snap = session.snapshot();
            if what(&snap) {
                return snap;
            }
            assert!(
                Instant::now() < deadline,
                "tiempo agotado; pantalla:\n{}",
                snap.text()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn shell_running(command: &str) -> (String, Vec<String>) {
        if cfg!(windows) {
            (
                "cmd.exe".into(),
                vec!["/d".into(), "/c".into(), command.into()],
            )
        } else {
            ("/bin/sh".into(), vec!["-c".into(), command.into()])
        }
    }

    #[test]
    fn runs_a_command_in_a_real_pty_and_detects_exit() {
        let options = Options {
            shell: Some(shell_running("echo hola-forja")),
            cols: 80,
            rows: 10,
            ..Options::default()
        };
        let session = Session::spawn(&options, || {}).unwrap();
        wait_for(&session, |s| s.text().contains("hola-forja"));
        let deadline = Instant::now() + Duration::from_secs(20);
        while !session.has_exited() {
            assert!(Instant::now() < deadline, "el proceso no termino");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    #[test]
    fn interactive_shell_gets_input_path_prefix_and_resize() {
        let shims = tempfile::tempdir().unwrap();
        let shell = if cfg!(windows) {
            ("cmd.exe".to_owned(), vec!["/d".to_owned(), "/q".to_owned()])
        } else {
            ("/bin/sh".to_owned(), Vec::new())
        };
        let options = Options {
            shell: Some(shell),
            cwd: Some(shims.path().to_path_buf()),
            path_prefix: Some(shims.path().to_path_buf()),
            cols: 200,
            rows: 12,
        };
        let mut session = Session::spawn(&options, || {}).unwrap();
        // Un programa que solo existe en la carpeta de shims: si se ejecuta por su
        // nombre, la carpeta esta en el PATH del shell (y no en el de este proceso).
        if cfg!(windows) {
            std::fs::write(shims.path().join("forja-sonda.cmd"), "@echo sonda-ok\r\n").unwrap();
        } else {
            let probe = shims.path().join("forja-sonda");
            std::fs::write(&probe, "#!/bin/sh\necho sonda-ok\n").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&probe, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
        }
        // Desde otra carpeta, para que no cuente el directorio actual.
        session.write(b"cd .. && forja-sonda\r".to_vec());
        wait_for(&session, |s| s.text().contains("sonda-ok"));

        session.resize(50, 8);
        assert_eq!(session.size(), (50, 8));
        let snap = session.snapshot();
        assert_eq!((snap.cols, snap.rows), (50, 8));

        assert!(session.key(&Key::Char("exit".into()), Mods::default()));
        assert!(session.key(&Key::Enter, Mods::default()));
        let deadline = Instant::now() + Duration::from_secs(20);
        while !session.has_exited() {
            assert!(Instant::now() < deadline, "el shell no salio");
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}
