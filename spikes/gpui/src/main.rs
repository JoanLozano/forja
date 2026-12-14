//! Prototipo del spike de UI con GPUI y el editor de `gpui-kit`.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gpui_kit::component::input::{Editor, EditorState};
use gpui_kit::component::*;
use gpui_kit::*;

/// Nodo del arbol de archivos; los hijos se leen al abrir la carpeta.
struct Node {
    path: PathBuf,
    name: String,
    is_dir: bool,
    expanded: bool,
    children: Option<Vec<Node>>,
}

impl Node {
    fn new(path: PathBuf) -> Self {
        let name = path
            .file_name()
            .map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
        let is_dir = path.is_dir();
        Self { path, name, is_dir, expanded: false, children: None }
    }

    fn children(&mut self) -> &mut Vec<Node> {
        self.children.get_or_insert_with(|| {
            let mut v: Vec<Node> = std::fs::read_dir(&self.path)
                .map(|it| it.filter_map(Result::ok).map(|e| Node::new(e.path())).collect())
                .unwrap_or_default();
            v.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.cmp(&b.name)));
            v
        })
    }

    /// Filas visibles: (profundidad, ruta, nombre, es carpeta, abierta).
    fn visible(&mut self, depth: usize, out: &mut Vec<(usize, PathBuf, String, bool, bool)>) {
        for child in self.children() {
            out.push((depth, child.path.clone(), child.name.clone(), child.is_dir, child.expanded));
            if child.is_dir && child.expanded {
                child.visible(depth + 1, out);
            }
        }
    }

    fn find(&mut self, path: &Path) -> Option<&mut Node> {
        if self.path == path {
            return Some(self);
        }
        if !path.starts_with(&self.path) {
            return None;
        }
        self.children.as_mut()?.iter_mut().find_map(|c| c.find(path))
    }
}

struct Bench {
    done: bool,
    started: Instant,
    secs: u64,
    last_insert: Instant,
    frames: u64,
    scroll: f32,
}

struct Spike {
    started: Instant,
    first_frame: bool,
    root: Node,
    open: Option<PathBuf>,
    editor: Entity<EditorState>,
    bench: Option<Bench>,
}

impl Spike {
    fn open_file(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                self.editor.update(cx, |state, cx| state.set_value(text, window, cx));
                self.open = Some(path.to_owned());
            }
            Err(e) => eprintln!("no se pudo abrir {}: {e}", path.display()),
        }
    }

    fn click(&mut self, path: PathBuf, is_dir: bool, window: &mut Window, cx: &mut Context<Self>) {
        if is_dir {
            if let Some(node) = self.root.find(&path) {
                node.expanded = !node.expanded;
            }
            cx.notify();
        } else {
            self.open_file(&path, window, cx);
        }
    }

    fn step_bench(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = &mut self.bench else { return };
        b.frames += 1;
        b.scroll += 40.0;
        let offset = point(px(0.), px(-b.scroll));
        let insert = b.last_insert.elapsed() >= Duration::from_millis(100);
        if insert {
            b.last_insert = Instant::now();
        }
        let elapsed = b.started.elapsed();
        if elapsed >= Duration::from_secs(b.secs) && !b.done {
            b.done = true;
            let fps = b.frames as f64 / elapsed.as_secs_f64();
            let len = self.editor.read(cx).value().len();
            eprintln!("frames={} fps={fps:.1} text_len={len}", b.frames);
            cx.quit();
            return;
        }
        self.editor.update(cx, |state, cx| {
            if insert {
                state.set_cursor_position(gpui_kit::component::input::Position::new(2, 10), window, cx);
                state.insert("x", window, cx);
            }
            state.set_scroll_offset(offset, cx);
        });
        window.request_animation_frame();
    }
}

impl Render for Spike {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.first_frame {
            self.first_frame = false;
            eprintln!("first_frame_ms={}", self.started.elapsed().as_millis());
        }
        self.step_bench(window, cx);

        let mut rows = Vec::new();
        self.root.visible(0, &mut rows);
        let tree = rows.into_iter().enumerate().map(|(i, (depth, path, name, is_dir, expanded))| {
            let label = if is_dir {
                format!("{} {name}", if expanded { "v" } else { ">" })
            } else {
                name
            };
            div()
                .id(("fila", i))
                .pl(px(8. + 14. * depth as f32))
                .py(px(2.))
                .cursor_pointer()
                .hover(|s| s.bg(cx.theme().accent))
                .child(label)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.click(path.clone(), is_dir, window, cx);
                }))
        });

        let title = self.open.as_ref().map_or("(sin archivo)".to_owned(), |p| p.display().to_string());
        div()
            .size_full()
            .flex()
            .flex_row()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_sm()
            .child(
                div()
                    .id("arbol")
                    .w(px(260.))
                    .h_full()
                    .overflow_y_scroll()
                    .border_r_1()
                    .border_color(cx.theme().border)
                    .children(tree),
            )
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(div().p(px(4.)).child(title))
                    .child(div().flex_1().child(Editor::new(&self.editor).h_full())),
            )
    }
}

fn main() {
    let started = Instant::now();
    let mut args = std::env::args().skip(1);
    let dir = PathBuf::from(args.next().unwrap_or_else(|| ".".to_owned()));
    let file = args.next().map(PathBuf::from);
    let bench_secs = std::env::var("SPIKE_BENCH").ok().and_then(|s| s.parse::<u64>().ok());

    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        let bounds = Bounds::centered(None, size(px(1200.), px(800.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions { title: Some("Spike GPUI".into()), ..Default::default() }),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, move |window, cx| {
            let editor = cx.new(|cx| EditorState::new(window, cx).language("rust").soft_wrap(false));
            let mut spike = Spike {
                started,
                first_frame: true,
                root: Node::new(dir),
                open: None,
                editor,
                bench: bench_secs.map(|secs| Bench {
                    done: false,
                    started: Instant::now(),
                    secs,
                    last_insert: Instant::now(),
                    frames: 0,
                    scroll: 0.0,
                }),
            };
            cx.new(|cx| {
                if let Some(f) = &file {
                    spike.open_file(f, window, cx);
                }
                spike
            })
        })
        .detach_and_log_err(cx);
    });
}
