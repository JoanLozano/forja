//! Prototipo del spike de UI con egui/eframe.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eframe::egui;

/// Nodo del arbol de archivos; los hijos se leen al abrir la carpeta.
struct Node {
    path: PathBuf,
    name: String,
    is_dir: bool,
    children: Option<Vec<Node>>,
}

impl Node {
    fn new(path: PathBuf) -> Self {
        let name = path
            .file_name()
            .map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
        let is_dir = path.is_dir();
        Self { path, name, is_dir, children: None }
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
}

struct Bench {
    done: bool,
    started: Instant,
    until: Instant,
    last_insert: Instant,
    frames: u64,
    frame_time: Duration,
}

struct App {
    started: Instant,
    first_frame: bool,
    root: Node,
    open: Option<PathBuf>,
    text: String,
    scroll: f32,
    bench: Option<Bench>,
}

impl App {
    fn open_file(&mut self, path: &Path) {
        match std::fs::read_to_string(path) {
            Ok(t) => {
                self.text = t;
                self.open = Some(path.to_owned());
                self.scroll = 0.0;
            }
            Err(e) => eprintln!("no se pudo abrir {}: {e}", path.display()),
        }
    }

    fn tree(ui: &mut egui::Ui, node: &mut Node, clicked: &mut Option<PathBuf>) {
        for child in node.children() {
            if child.is_dir {
                egui::CollapsingHeader::new(&child.name)
                    .id_salt(&child.path)
                    .show(ui, |ui| Self::tree(ui, child, clicked));
            } else if ui.selectable_label(false, &child.name).clicked() {
                *clicked = Some(child.path.clone());
            }
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let frame_start = Instant::now();
        if self.first_frame {
            self.first_frame = false;
            eprintln!("first_frame_ms={}", self.started.elapsed().as_millis());
        }

        let mut clicked = None;
        egui::Panel::left("arbol").default_size(260.0).show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| Self::tree(ui, &mut self.root, &mut clicked));
        });
        if let Some(p) = clicked {
            self.open_file(&p);
        }

        let mut quit = false;
        if let Some(b) = &mut self.bench {
            self.scroll += 40.0;
            if b.last_insert.elapsed() >= Duration::from_millis(100) {
                b.last_insert = Instant::now();
                let at = self.text.char_indices().nth(200).map_or(0, |(i, _)| i);
                self.text.insert(at, 'x');
            }
            quit = Instant::now() >= b.until;
        }

        egui::CentralPanel::default().show(ui, |ui| {
            let title = self.open.as_ref().map_or("(sin archivo)".to_owned(), |p| p.display().to_string());
            ui.label(title);
            let mut area = egui::ScrollArea::both().auto_shrink(false);
            if self.bench.is_some() {
                area = area.vertical_scroll_offset(self.scroll);
            }
            area.show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut self.text)
                        .code_editor()
                        .desired_width(f32::INFINITY),
                );
            });
        });

        if let Some(b) = &mut self.bench {
            b.frames += 1;
            b.frame_time += frame_start.elapsed();
            ctx.request_repaint();
            if quit && !b.done {
                b.done = true;
                let avg = b.frame_time.as_secs_f64() * 1000.0 / b.frames.max(1) as f64;
                eprintln!(
                    "frames={} fps={:.1} avg_update_ms={avg:.2} text_len={}",
                    b.frames,
                    b.frames as f64 / b.started.elapsed().as_secs_f64(),
                    self.text.len()
                );
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }
}

fn main() -> eframe::Result {
    let started = Instant::now();
    let mut args = std::env::args().skip(1);
    let dir = PathBuf::from(args.next().unwrap_or_else(|| ".".to_owned()));
    let file = args.next().map(PathBuf::from);
    let bench = std::env::var("SPIKE_BENCH")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .map(|secs| Bench {
            done: false,
            started: Instant::now(),
            until: Instant::now() + Duration::from_secs(secs),
            last_insert: Instant::now(),
            frames: 0,
            frame_time: Duration::ZERO,
        });

    let mut app = App {
        started,
        first_frame: true,
        root: Node::new(dir),
        open: None,
        text: String::new(),
        scroll: 0.0,
        bench,
    };
    if let Some(f) = file {
        app.open_file(&f);
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1200.0, 800.0])
            .with_title("Spike egui"),
        ..Default::default()
    };
    eframe::run_native("spike-egui", options, Box::new(|_cc| Ok(Box::new(app))))
}
