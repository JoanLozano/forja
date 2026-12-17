//! Terminal integrada: un shell en un PTY con emulacion VT (`alacritty_terminal`).
//!
//! No depende de ninguna interfaz. La UI pide una [`Snapshot`] de lo visible, la
//! dibuja y envia teclas con [`Session::key`].

mod keys;
mod session;
mod snapshot;

pub use keys::{Key, Mods, encode as encode_key};
pub use session::{Error, Options, SCROLLBACK_LINES, Session};
pub use snapshot::{CursorPos, Run, Snapshot, TermColor, ansi_rgb};
