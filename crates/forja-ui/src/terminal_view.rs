//! Panel de terminal: dibuja la foto de [`Session`] y le pasa el teclado.
//!
//! Una linea de texto con tramos de color por fila (no un elemento por celda), asi
//! que dibujar cuesta lo mismo con colores que sin ellos.
//!
//! El texto escrito llega por el manejador de entrada de la ventana (asi funcionan
//! teclas muertas, IME, `AltGr` y el selector de emojis); las teclas especiales y los
//! atajos con Ctrl o Alt llegan como pulsaciones.

use std::path::PathBuf;

use forja_core::terminal::{self, Key, Mods, Options, Run, Session, Snapshot, TermColor};
use std::ops::Range;

use gpui_kit::{
    App, Bounds, ClipboardItem, Context, ElementInputHandler, EntityInputHandler, FocusHandle,
    Focusable, Font, FontStyle, FontWeight, HighlightStyle, Hsla, InteractiveElement as _,
    IntoElement, KeyDownEvent, Keystroke, MouseButton, ParentElement, Pixels, Point, Render,
    ScrollEvent, SharedString, StrikethroughStyle, Styled, StyledText, Task, UTF16Selection,
    UnderlineStyle, Window, canvas, div, font, point, px, rgb, size,
};

/// Alto fijo del panel (redimensionarlo queda para el pulido de interfaz).
pub(crate) const PANEL_HEIGHT: f32 = 260.;
/// Margen interior del panel.
const PADDING: f32 = 6.;
/// Interlineado respecto al tamano de letra.
const LINE_HEIGHT_FACTOR: f32 = 1.3;
/// Fondo y texto por defecto: la paleta ANSI esta pensada para fondo oscuro.
const BACKGROUND: u32 = 0x1e_1e_1e;
const FOREGROUND: u32 = 0xcc_cc_cc;

/// Panel de terminal con su shell.
pub(crate) struct TerminalView {
    session: Option<Session>,
    options: Options,
    error: Option<String>,
    focus: FocusHandle,
    wakeups: async_channel::Sender<()>,
    /// Fraccion de linea acumulada al hacer scroll con touchpad.
    scroll_remainder: f32,
    /// Celda del cursor relativa al panel, para colocar la ventana del IME.
    cursor_cell: Option<Bounds<Pixels>>,
    _pump: Task<()>,
}

impl Focusable for TerminalView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TerminalView {
    /// Crea el panel y lanza el shell en `cwd`, con `shims` delante del `PATH`.
    pub(crate) fn new(cwd: PathBuf, shims: Option<PathBuf>, cx: &mut Context<Self>) -> Self {
        // Canal de capacidad 1: muchas salidas seguidas se juntan en un solo redibujado.
        let (tx, rx) = async_channel::bounded::<()>(1);
        let pump = cx.spawn(async move |this, cx| {
            while rx.recv().await.is_ok() {
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        });
        let options = Options {
            shell: None,
            cwd: Some(cwd),
            path_prefix: shims,
            cols: 80,
            rows: 12,
        };
        let mut view = Self {
            session: None,
            options,
            error: None,
            focus: cx.focus_handle(),
            wakeups: tx,
            scroll_remainder: 0.,
            cursor_cell: None,
            _pump: pump,
        };
        view.start();
        view
    }

    /// Lanza (o relanza) el shell.
    fn start(&mut self) {
        let tx = self.wakeups.clone();
        let notify = move || {
            let _ = tx.try_send(());
        };
        match Session::spawn(&self.options, notify) {
            Ok(session) => {
                self.session = Some(session);
                self.error = None;
            }
            Err(e) => {
                self.session = None;
                self.error = Some(e.to_string());
            }
        }
    }

    /// Escribe `line` en el shell y pulsa Enter (relanza el shell si habia salido).
    pub(crate) fn run_line(&mut self, line: &str, cx: &mut Context<Self>) {
        if self.exited() {
            self.start();
        }
        if let Some(session) = &self.session {
            session.scroll_to_bottom();
            session.write(format!("{line}\r").into_bytes());
        }
        cx.notify();
    }

    fn exited(&self) -> bool {
        self.session.as_ref().is_none_or(Session::has_exited)
    }

    fn key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let stroke = &event.keystroke;
        if self.exited() {
            if stroke.key == "enter" {
                self.start();
                cx.notify();
            }
            cx.stop_propagation();
            return;
        }
        let Some(session) = &self.session else {
            return;
        };
        let m = stroke.modifiers;
        if m.control && m.shift && stroke.key.eq_ignore_ascii_case("v") {
            if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                session.paste(&text);
            }
            cx.stop_propagation();
            return;
        }
        if let Some((key, mods)) = map_key(stroke)
            && session.key(&key, mods)
        {
            cx.stop_propagation();
        }
    }

    fn scroll(&mut self, event: &ScrollEvent, line_height: Pixels, cx: &mut Context<Self>) {
        let Some(session) = &self.session else {
            return;
        };
        let delta = event.delta.pixel_delta(line_height).y / line_height;
        self.scroll_remainder += delta;
        let lines = self.scroll_remainder.trunc();
        self.scroll_remainder -= lines;
        if lines != 0. {
            // Positivo = rueda hacia arriba = hacia el historial.
            #[allow(clippy::cast_possible_truncation)] // unas pocas lineas por evento
            session.scroll(lines as i32);
            cx.notify();
        }
    }
}

/// Traduce una pulsacion de GPUI a la tecla del nucleo. Devuelve `None` para el
/// texto normal, que llega despues por el manejador de entrada.
fn map_key(stroke: &Keystroke) -> Option<(Key, Mods)> {
    let m = stroke.modifiers;
    // AltGr en Windows llega como Ctrl+Alt con el caracter ya compuesto (por ejemplo `@`):
    // es texto, no un atajo.
    let alt_gr = m.control && m.alt && stroke.key_char.is_some();
    let shortcut = (m.control || m.alt) && !alt_gr;
    let mods = Mods {
        ctrl: m.control && shortcut,
        alt: m.alt && shortcut,
        shift: m.shift,
    };
    let key = match stroke.key.as_str() {
        "enter" => Key::Enter,
        "backspace" => Key::Backspace,
        "tab" => Key::Tab,
        "escape" => Key::Escape,
        "up" => Key::Up,
        "down" => Key::Down,
        "left" => Key::Left,
        "right" => Key::Right,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" => Key::PageUp,
        "pagedown" => Key::PageDown,
        "insert" => Key::Insert,
        "delete" => Key::Delete,
        "space" if shortcut => Key::Char(" ".to_owned()),
        other => match other.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()) {
            Some(n) => Key::F(n),
            None if shortcut && other.chars().count() == 1 => Key::Char(other.to_owned()),
            None => return None,
        },
    };
    Some((key, mods))
}

fn term_color(color: TermColor, default: u32) -> Hsla {
    let value = match color {
        TermColor::Default => default,
        TermColor::Ansi(index) => {
            let (r, g, b) = terminal::ansi_rgb(index);
            u32::from_be_bytes([0, r, g, b])
        }
        TermColor::Rgb(r, g, b) => u32::from_be_bytes([0, r, g, b]),
    };
    rgb(value).into()
}

fn highlight(run: &Run) -> HighlightStyle {
    HighlightStyle {
        color: Some(term_color(run.fg, FOREGROUND)),
        background_color: (run.bg != TermColor::Default).then(|| term_color(run.bg, BACKGROUND)),
        font_weight: run.bold.then_some(FontWeight::BOLD),
        font_style: run.italic.then_some(FontStyle::Italic),
        underline: run.underline.then(|| UnderlineStyle {
            thickness: px(1.),
            ..UnderlineStyle::default()
        }),
        strikethrough: run.strikeout.then(|| StrikethroughStyle {
            thickness: px(1.),
            ..StrikethroughStyle::default()
        }),
        ..HighlightStyle::default()
    }
}

/// Texto de una fila y sus tramos de estilo en bytes.
fn styled_line(runs: &[Run]) -> StyledText {
    let mut text = String::new();
    let mut highlights = Vec::with_capacity(runs.len());
    for run in runs {
        let start = text.len();
        text.push_str(&run.text);
        highlights.push((start..text.len(), highlight(run)));
    }
    if text.is_empty() {
        return StyledText::new(" ");
    }
    StyledText::new(SharedString::from(text)).with_highlights(highlights)
}

/// Medidas de una celda con la fuente monoespaciada.
struct Metrics {
    font: Font,
    font_size: Pixels,
    cell_width: Pixels,
    line_height: Pixels,
}

fn metrics(window: &Window, cx: &App) -> Metrics {
    let theme = gpui_kit::component::ActiveTheme::theme(cx);
    let font = font(theme.mono_font_family.clone());
    let font_size = theme.mono_font_size;
    let text_system = window.text_system();
    let font_id = text_system.resolve_font(&font);
    let cell_width = text_system
        .advance(font_id, font_size, 'm')
        .map_or(font_size * 0.6, |size| size.width);
    let line_height = (font_size * LINE_HEIGHT_FACTOR).round();
    Metrics {
        font,
        font_size,
        cell_width,
        line_height,
    }
}

/// Columnas y filas que caben en `width` x `height`.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // valores positivos y pequenos
fn grid_size(width: Pixels, height: Pixels, m: &Metrics) -> (u16, u16) {
    let cols = ((width - px(2. * PADDING)) / m.cell_width).floor().max(2.);
    let rows = ((height - px(2. * PADDING)) / m.line_height)
        .floor()
        .max(1.);
    (cols.min(1000.) as u16, rows.min(500.) as u16)
}

impl TerminalView {
    /// Ajusta el tamano del shell al espacio del panel (`width` de ancho).
    pub(crate) fn fit(&mut self, width: Pixels, window: &Window, cx: &App) {
        let m = metrics(window, cx);
        let (cols, rows) = grid_size(width, px(PANEL_HEIGHT), &m);
        self.options.cols = cols;
        self.options.rows = rows;
        if let Some(session) = &mut self.session {
            session.resize(cols, rows);
        }
    }

    fn render_lines(&mut self, snapshot: &Snapshot, m: &Metrics, focused: bool) -> gpui_kit::Div {
        self.cursor_cell = snapshot.cursor.map(|cursor| {
            #[allow(clippy::cast_precision_loss)] // filas y columnas pequenas
            let origin = point(
                px(PADDING) + m.cell_width * cursor.col as f32,
                px(PADDING) + m.line_height * cursor.row as f32,
            );
            Bounds::new(origin, size(m.cell_width, m.line_height))
        });
        let lines = snapshot.lines.iter().map(|runs| {
            div()
                .h(m.line_height)
                .whitespace_nowrap()
                .overflow_hidden()
                .child(styled_line(runs))
        });
        let mut content = div().relative().children(lines);
        if let Some(cursor) = snapshot.cursor.filter(|_| !self.exited()) {
            #[allow(clippy::cast_precision_loss)] // filas y columnas pequenas
            let (left, top) = (
                m.cell_width * cursor.col as f32,
                m.line_height * cursor.row as f32,
            );
            let color: Hsla = rgb(FOREGROUND).into();
            let block = div()
                .absolute()
                .left(left)
                .top(top)
                .w(m.cell_width)
                .h(m.line_height);
            content = content.child(if focused {
                block.bg(color.opacity(0.5))
            } else {
                block.border_1().border_color(color.opacity(0.6))
            });
        }
        content
    }
}

impl Render for TerminalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = metrics(window, cx);
        let focused = self.focus.is_focused(window);
        let line_height = m.line_height;

        let body = match (&self.session, &self.error) {
            (_, Some(error)) => div()
                .text_color(rgb(0xf1_4c_4c))
                .child(format!("{error}. Pulsa Enter para reintentar.")),
            (Some(session), None) => {
                let snapshot = session.snapshot();
                self.render_lines(&snapshot, &m, focused)
            }
            (None, None) => div(),
        };

        // El manejador de entrada se registra al pintar, con los limites del panel.
        let entity = cx.entity();
        let focus = self.focus.clone();
        let input = canvas(
            |_, _, _| {},
            move |bounds, (), window, cx| {
                window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx);
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();

        div()
            .id("terminal")
            .relative()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                this.key_down(event, cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.focus.focus(window, cx)),
            )
            .on_scroll(cx.listener(move |this, event: &ScrollEvent, _window, cx| {
                this.scroll(event, line_height, cx);
            }))
            .size_full()
            .overflow_hidden()
            .p(px(PADDING))
            .bg(rgb(BACKGROUND))
            .text_color(rgb(FOREGROUND))
            .font(m.font)
            .text_size(m.font_size)
            .line_height(m.line_height)
            .child(input)
            .child(body)
            .children(self.session.as_ref().filter(|s| s.has_exited()).map(|_| {
                // Encima del contenido, abajo a la derecha: siempre visible.
                div()
                    .absolute()
                    .bottom(px(PADDING))
                    .right(px(PADDING))
                    .px(px(6.))
                    .rounded(px(3.))
                    .bg(rgb(0x3a_3a_3a))
                    .text_color(rgb(0xdd_dd_dd))
                    .child("Proceso terminado · Enter para reiniciar")
            }))
    }
}

impl EntityInputHandler for TerminalView {
    fn text_for_range(
        &mut self,
        _range: Range<usize>,
        _adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: 0..0,
            reversed: false,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        None
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {}

    fn paste(&mut self, item: ClipboardItem, _window: &mut Window, _cx: &mut Context<Self>) {
        if let (Some(session), Some(text)) = (&self.session, item.text()) {
            session.paste(&text);
        }
    }

    /// Texto ya compuesto (una letra, `ñ`, `á`, un emoji...): va directo al shell.
    fn replace_text_in_range(
        &mut self,
        _range: Option<Range<usize>>,
        text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if text.is_empty() || self.exited() {
            return;
        }
        if let Some(session) = &self.session {
            session.scroll_to_bottom();
            session.write(text.as_bytes().to_vec());
            cx.notify();
        }
    }

    /// Composicion en curso de un IME: no se envia hasta que se confirma.
    fn replace_and_mark_text_in_range(
        &mut self,
        _range: Option<Range<usize>>,
        _new_text: &str,
        _new_selected_range: Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
    }

    fn bounds_for_range(
        &mut self,
        _range_utf16: Range<usize>,
        element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let cell = self.cursor_cell?;
        Some(Bounds::new(element_bounds.origin + cell.origin, cell.size))
    }

    fn character_index_for_point(
        &mut self,
        _point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stroke(source: &'static str) -> Keystroke {
        Keystroke::parse(source).unwrap()
    }

    #[test]
    fn maps_common_keys() {
        assert_eq!(map_key(&stroke("enter")).unwrap().0, Key::Enter);
        assert_eq!(map_key(&stroke("f5")).unwrap().0, Key::F(5));
        let (key, mods) = map_key(&stroke("ctrl-c")).unwrap();
        assert_eq!(key, Key::Char("c".into()));
        assert!(mods.ctrl);
        let (key, mods) = map_key(&stroke("shift-up")).unwrap();
        assert_eq!(key, Key::Up);
        assert!(mods.shift);
    }

    #[test]
    fn plain_text_and_altgr_go_through_the_input_handler() {
        let mut plain = stroke("a");
        plain.key_char = Some("a".into());
        assert_eq!(map_key(&plain), None);
        assert_eq!(map_key(&stroke("space")), None);
        let mut altgr = stroke("ctrl-alt-2");
        altgr.key_char = Some("@".into());
        assert_eq!(map_key(&altgr), None);
        // Alt + letra sin caracter compuesto sigue siendo un atajo (ESC + letra).
        let (key, mods) = map_key(&stroke("alt-b")).unwrap();
        assert_eq!(key, Key::Char("b".into()));
        assert!(mods.alt);
    }

    #[test]
    fn colors_resolve_from_the_palette() {
        assert_eq!(
            term_color(TermColor::Default, FOREGROUND),
            rgb(FOREGROUND).into()
        );
        assert_eq!(term_color(TermColor::Ansi(1), 0), rgb(0xcd_31_31).into());
        assert_eq!(
            term_color(TermColor::Rgb(1, 2, 3), 0),
            rgb(0x01_02_03).into()
        );
    }
}
