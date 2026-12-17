//! Traduccion de teclas a los bytes que espera un shell (xterm).

/// Tecla pulsada, independiente de la interfaz.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Key {
    /// Texto escrito (una letra, un simbolo, un caracter compuesto como `ñ`).
    Char(String),
    /// Intro.
    Enter,
    /// Retroceso.
    Backspace,
    /// Tabulador.
    Tab,
    /// Escape.
    Escape,
    /// Flecha arriba.
    Up,
    /// Flecha abajo.
    Down,
    /// Flecha izquierda.
    Left,
    /// Flecha derecha.
    Right,
    /// Inicio.
    Home,
    /// Fin.
    End,
    /// Re Pag.
    PageUp,
    /// Av Pag.
    PageDown,
    /// Insertar.
    Insert,
    /// Suprimir.
    Delete,
    /// Tecla de funcion F1 a F12.
    F(u8),
}

/// Modificadores activos.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // son cuatro teclas independientes
pub struct Mods {
    /// Ctrl.
    pub ctrl: bool,
    /// Alt.
    pub alt: bool,
    /// Mayusculas.
    pub shift: bool,
}

impl Mods {
    /// Parametro de modificador xterm (`1` = ninguno).
    fn xterm_param(self) -> u8 {
        1 + u8::from(self.shift) + 2 * u8::from(self.alt) + 4 * u8::from(self.ctrl)
    }

    fn any(self) -> bool {
        self.ctrl || self.alt || self.shift
    }
}

/// Bytes para `key` con `mods`. `app_cursor` es el modo de cursor de aplicacion
/// (lo activan programas como `vim` o `less`). `None` si la tecla no envia nada.
#[must_use]
pub fn encode(key: &Key, mods: Mods, app_cursor: bool) -> Option<Vec<u8>> {
    let bytes = match key {
        Key::Char(text) => return encode_char(text, mods),
        Key::Enter => b"\r".to_vec(),
        Key::Backspace if mods.ctrl => vec![0x08],
        Key::Backspace => vec![0x7f],
        Key::Tab if mods.shift => b"\x1b[Z".to_vec(),
        Key::Tab => b"\t".to_vec(),
        Key::Escape => vec![0x1b],
        Key::Up => cursor_key(b'A', mods, app_cursor),
        Key::Down => cursor_key(b'B', mods, app_cursor),
        Key::Right => cursor_key(b'C', mods, app_cursor),
        Key::Left => cursor_key(b'D', mods, app_cursor),
        Key::Home => cursor_key(b'H', mods, app_cursor),
        Key::End => cursor_key(b'F', mods, app_cursor),
        Key::Insert => tilde_key(2, mods),
        Key::Delete => tilde_key(3, mods),
        Key::PageUp => tilde_key(5, mods),
        Key::PageDown => tilde_key(6, mods),
        Key::F(n @ 1..=4) => {
            let letter = b'P' + (n - 1);
            if mods.any() {
                format!("\x1b[1;{}{}", mods.xterm_param(), letter as char).into_bytes()
            } else {
                vec![0x1b, b'O', letter]
            }
        }
        Key::F(n @ 5..=12) => {
            let code = [15, 17, 18, 19, 20, 21, 23, 24][usize::from(n - 5)];
            tilde_key(code, mods)
        }
        Key::F(_) => return None,
    };
    let needs_alt_prefix = mods.alt && matches!(key, Key::Enter | Key::Backspace | Key::Escape);
    Some(if needs_alt_prefix {
        alt_prefixed(bytes)
    } else {
        bytes
    })
}

fn encode_char(text: &str, mods: Mods) -> Option<Vec<u8>> {
    if text.is_empty() {
        return None;
    }
    let mut bytes = if mods.ctrl {
        let mut chars = text.chars();
        let c = chars.next()?;
        if chars.next().is_some() {
            return None;
        }
        vec![control_byte(c)?]
    } else {
        text.as_bytes().to_vec()
    };
    if mods.alt {
        bytes = alt_prefixed(bytes);
    }
    Some(bytes)
}

/// Byte de control para Ctrl + `c`, como en xterm.
fn control_byte(c: char) -> Option<u8> {
    let c = c.to_ascii_lowercase();
    match c {
        'a'..='z' => Some(c as u8 - b'a' + 1),
        '@' | ' ' | '2' => Some(0),
        '[' | '3' => Some(0x1b),
        '\\' | '4' => Some(0x1c),
        ']' | '5' => Some(0x1d),
        '^' | '6' => Some(0x1e),
        '_' | '-' | '7' => Some(0x1f),
        '?' | '8' => Some(0x7f),
        _ => None,
    }
}

fn alt_prefixed(mut bytes: Vec<u8>) -> Vec<u8> {
    bytes.insert(0, 0x1b);
    bytes
}

fn cursor_key(letter: u8, mods: Mods, app_cursor: bool) -> Vec<u8> {
    if mods.any() {
        format!("\x1b[1;{}{}", mods.xterm_param(), letter as char).into_bytes()
    } else if app_cursor {
        vec![0x1b, b'O', letter]
    } else {
        vec![0x1b, b'[', letter]
    }
}

fn tilde_key(code: u8, mods: Mods) -> Vec<u8> {
    if mods.any() {
        format!("\x1b[{code};{}~", mods.xterm_param()).into_bytes()
    } else {
        format!("\x1b[{code}~").into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Mods = Mods {
        ctrl: false,
        alt: false,
        shift: false,
    };
    const CTRL: Mods = Mods {
        ctrl: true,
        alt: false,
        shift: false,
    };
    const ALT: Mods = Mods {
        ctrl: false,
        alt: true,
        shift: false,
    };

    #[allow(clippy::needless_pass_by_value)] // mas legible en las aserciones
    fn enc(key: Key, mods: Mods) -> Vec<u8> {
        encode(&key, mods, false).unwrap()
    }

    #[test]
    fn plain_text_and_utf8() {
        assert_eq!(enc(Key::Char("a".into()), NONE), b"a");
        assert_eq!(enc(Key::Char("ñ".into()), NONE), "ñ".as_bytes());
        assert_eq!(enc(Key::Char("x".into()), ALT), b"\x1bx");
        assert_eq!(encode(&Key::Char(String::new()), NONE, false), None);
    }

    #[test]
    fn control_characters() {
        assert_eq!(enc(Key::Char("c".into()), CTRL), [0x03]); // interrumpir
        assert_eq!(enc(Key::Char("D".into()), CTRL), [0x04]);
        assert_eq!(enc(Key::Char("[".into()), CTRL), [0x1b]);
        assert_eq!(enc(Key::Char(" ".into()), CTRL), [0x00]);
        assert_eq!(encode(&Key::Char("é".into()), CTRL, false), None);
    }

    #[test]
    fn editing_keys() {
        assert_eq!(enc(Key::Enter, NONE), b"\r");
        assert_eq!(enc(Key::Backspace, NONE), [0x7f]);
        assert_eq!(enc(Key::Backspace, CTRL), [0x08]);
        assert_eq!(enc(Key::Backspace, ALT), [0x1b, 0x7f]);
        assert_eq!(enc(Key::Tab, NONE), b"\t");
        let shift = Mods {
            shift: true,
            ..NONE
        };
        assert_eq!(enc(Key::Tab, shift), b"\x1b[Z");
        assert_eq!(enc(Key::Delete, NONE), b"\x1b[3~");
        assert_eq!(enc(Key::PageUp, NONE), b"\x1b[5~");
    }

    #[test]
    fn cursor_keys_and_application_mode() {
        assert_eq!(enc(Key::Up, NONE), b"\x1b[A");
        assert_eq!(encode(&Key::Up, NONE, true).unwrap(), b"\x1bOA");
        assert_eq!(enc(Key::Left, CTRL), b"\x1b[1;5D");
        assert_eq!(enc(Key::Home, NONE), b"\x1b[H");
        assert_eq!(enc(Key::End, NONE), b"\x1b[F");
    }

    #[test]
    fn function_keys() {
        assert_eq!(enc(Key::F(1), NONE), b"\x1bOP");
        assert_eq!(enc(Key::F(4), NONE), b"\x1bOS");
        assert_eq!(enc(Key::F(5), NONE), b"\x1b[15~");
        assert_eq!(enc(Key::F(12), NONE), b"\x1b[24~");
        assert_eq!(enc(Key::F(5), CTRL), b"\x1b[15;5~");
        assert_eq!(encode(&Key::F(13), NONE, false), None);
    }
}
