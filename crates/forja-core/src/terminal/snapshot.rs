//! Foto de lo visible en la terminal, lista para dibujar sin depender de
//! `alacritty_terminal` en la interfaz.

use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::Dimensions as _;
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::{Term, TermMode};
use alacritty_terminal::vte::ansi::{Color, NamedColor};

/// Color de una celda.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TermColor {
    /// Color por defecto del tema (texto o fondo, segun donde se use).
    Default,
    /// Color de la paleta de 256 (0-15 son los ANSI, que el tema puede cambiar).
    Ansi(u8),
    /// Color exacto.
    Rgb(u8, u8, u8),
}

/// Tramo de texto con el mismo estilo dentro de una linea.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // estilos independientes de la celda
pub struct Run {
    /// Texto del tramo.
    pub text: String,
    /// Color del texto.
    pub fg: TermColor,
    /// Color del fondo.
    pub bg: TermColor,
    /// Negrita.
    pub bold: bool,
    /// Cursiva.
    pub italic: bool,
    /// Subrayado.
    pub underline: bool,
    /// Tachado.
    pub strikeout: bool,
}

/// Posicion del cursor en la foto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CursorPos {
    /// Fila visible, desde arriba.
    pub row: usize,
    /// Columna.
    pub col: usize,
}

/// Contenido visible de la terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    /// Filas visibles, cada una como tramos de estilo.
    pub lines: Vec<Vec<Run>>,
    /// Cursor, si se ve (oculto por el programa o fuera de vista al hacer scroll).
    pub cursor: Option<CursorPos>,
    /// Columnas de la terminal.
    pub cols: usize,
    /// Filas visibles.
    pub rows: usize,
    /// Lineas desplazadas hacia el historial (0 = al final).
    pub display_offset: usize,
}

impl Snapshot {
    /// Texto plano de una fila, sin espacios al final.
    #[must_use]
    pub fn line_text(&self, row: usize) -> String {
        self.lines.get(row).map_or_else(String::new, |runs| {
            let text: String = runs.iter().map(|r| r.text.as_str()).collect();
            text.trim_end().to_owned()
        })
    }

    /// Texto plano de todas las filas visibles, una por linea.
    #[must_use]
    pub fn text(&self) -> String {
        (0..self.lines.len())
            .map(|row| self.line_text(row))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

pub(crate) fn build<T: EventListener>(term: &Term<T>) -> Snapshot {
    let content = term.renderable_content();
    let rows = term.screen_lines();
    let cols = term.columns();
    let offset = content.display_offset;
    let mut lines: Vec<Vec<Run>> = vec![Vec::new(); rows];

    for indexed in content.display_iter {
        let Ok(row) = usize::try_from(indexed.point.line.0 + i32::try_from(offset).unwrap_or(0))
        else {
            continue;
        };
        let Some(line) = lines.get_mut(row) else {
            continue;
        };
        push_cell(line, indexed.cell);
    }

    let cursor_visible = content.mode.contains(TermMode::SHOW_CURSOR);
    let cursor = usize::try_from(content.cursor.point.line.0 + i32::try_from(offset).unwrap_or(0))
        .ok()
        .filter(|row| cursor_visible && *row < rows)
        .map(|row| CursorPos {
            row,
            col: content.cursor.point.column.0,
        });

    Snapshot {
        lines,
        cursor,
        cols,
        rows,
        display_offset: offset,
    }
}

fn push_cell(line: &mut Vec<Run>, cell: &Cell) {
    if cell
        .flags
        .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
    {
        return;
    }
    let (mut fg, mut bg) = (color(cell.fg), color(cell.bg));
    if cell.flags.contains(Flags::INVERSE) {
        std::mem::swap(&mut fg, &mut bg);
    }
    let hidden = cell.flags.contains(Flags::HIDDEN);
    let style = Run {
        text: String::new(),
        fg,
        bg,
        bold: cell.flags.contains(Flags::BOLD),
        italic: cell.flags.contains(Flags::ITALIC),
        underline: cell.flags.intersects(Flags::ALL_UNDERLINES),
        strikeout: cell.flags.contains(Flags::STRIKEOUT),
    };
    let run = match line.last_mut() {
        Some(last) if same_style(last, &style) => last,
        _ => {
            line.push(style);
            line.last_mut().expect("recien anadido")
        }
    };
    if hidden {
        run.text.push(' ');
        return;
    }
    run.text.push(cell.c);
    if let Some(extra) = cell.zerowidth() {
        run.text.extend(extra);
    }
}

fn same_style(a: &Run, b: &Run) -> bool {
    a.fg == b.fg
        && a.bg == b.bg
        && a.bold == b.bold
        && a.italic == b.italic
        && a.underline == b.underline
        && a.strikeout == b.strikeout
}

fn color(color: Color) -> TermColor {
    match color {
        Color::Spec(rgb) => TermColor::Rgb(rgb.r, rgb.g, rgb.b),
        Color::Indexed(index) => TermColor::Ansi(index),
        Color::Named(named) => named_color(named),
    }
}

fn named_color(named: NamedColor) -> TermColor {
    use NamedColor as N;
    let index = match named {
        N::Black | N::DimBlack => 0,
        N::Red | N::DimRed => 1,
        N::Green | N::DimGreen => 2,
        N::Yellow | N::DimYellow => 3,
        N::Blue | N::DimBlue => 4,
        N::Magenta | N::DimMagenta => 5,
        N::Cyan | N::DimCyan => 6,
        N::White | N::DimWhite => 7,
        N::BrightBlack => 8,
        N::BrightRed => 9,
        N::BrightGreen => 10,
        N::BrightYellow => 11,
        N::BrightBlue => 12,
        N::BrightMagenta => 13,
        N::BrightCyan => 14,
        N::BrightWhite => 15,
        _ => return TermColor::Default,
    };
    TermColor::Ansi(index)
}

/// Paleta ANSI por defecto (0-15), tonos parecidos a los de VS Code.
const ANSI_16: [(u8, u8, u8); 16] = [
    (0x00, 0x00, 0x00),
    (0xcd, 0x31, 0x31),
    (0x0d, 0xbc, 0x79),
    (0xe5, 0xe5, 0x10),
    (0x24, 0x72, 0xc8),
    (0xbc, 0x3f, 0xbc),
    (0x11, 0xa8, 0xcd),
    (0xe5, 0xe5, 0xe5),
    (0x66, 0x66, 0x66),
    (0xf1, 0x4c, 0x4c),
    (0x23, 0xd1, 0x8b),
    (0xf5, 0xf5, 0x43),
    (0x3b, 0x8e, 0xea),
    (0xd6, 0x70, 0xd6),
    (0x29, 0xb8, 0xdb),
    (0xff, 0xff, 0xff),
];

/// RGB de un color de la paleta de 256 de xterm.
#[must_use]
pub fn ansi_rgb(index: u8) -> (u8, u8, u8) {
    match index {
        0..=15 => ANSI_16[usize::from(index)],
        16..=231 => {
            let i = index - 16;
            let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            (level(i / 36), level((i / 6) % 6), level(i % 6))
        }
        232..=255 => {
            let v = 8 + (index - 232) * 10;
            (v, v, v)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_cube_and_grays() {
        assert_eq!(ansi_rgb(1), (0xcd, 0x31, 0x31));
        assert_eq!(ansi_rgb(16), (0, 0, 0));
        assert_eq!(ansi_rgb(21), (0, 0, 255));
        assert_eq!(ansi_rgb(231), (255, 255, 255));
        assert_eq!(ansi_rgb(232), (8, 8, 8));
        assert_eq!(ansi_rgb(255), (238, 238, 238));
    }

    #[test]
    fn named_colors_map_to_ansi_indices() {
        assert_eq!(named_color(NamedColor::Red), TermColor::Ansi(1));
        assert_eq!(named_color(NamedColor::BrightCyan), TermColor::Ansi(14));
        assert_eq!(named_color(NamedColor::Foreground), TermColor::Default);
    }
}
