//! Pestana "Puertos" del panel inferior: procesos que escuchan en un puerto y
//! boton para cerrarlos, con confirmacion.
//!
//! Leer la tabla de sockets y cerrar procesos se hace fuera del hilo de la interfaz.
//! La lista se refresca sola cada pocos segundos, pero solo mientras la pestana esta
//! visible: con el panel cerrado no gasta nada.

use std::time::Duration;

use forja_core::ports::{self, KillOutcome, PortEntry};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{IconName, Sizable as _};
use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement, PromptLevel, Render, SharedString, StatefulInteractiveElement as _, Styled,
    Subscription, Task, Window, div, px,
};

/// Cada cuanto se refresca la lista con la pestana visible.
const REFRESH_EVERY: Duration = Duration::from_secs(3);

pub(crate) struct PortsView {
    entries: Vec<PortEntry>,
    filter: Entity<InputState>,
    /// Mensaje bajo la tabla: error al listar o resultado de cerrar un proceso.
    message: Option<(SharedString, bool)>,
    /// Refresco periodico; solo existe mientras la pestana esta visible.
    poll: Option<Task<()>>,
    _filter_events: Subscription,
}

impl PortsView {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter =
            cx.new(|cx| InputState::new(window, cx).placeholder("Filtrar por puerto o proceso"));
        let filter_events = cx.subscribe(&filter, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        Self {
            entries: Vec::new(),
            filter,
            message: None,
            poll: None,
            _filter_events: filter_events,
        }
    }

    /// Empieza o detiene el refresco periodico segun la pestana se vea o no.
    pub(crate) fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if !visible {
            self.poll = None;
            return;
        }
        if self.poll.is_some() {
            return;
        }
        self.poll = Some(cx.spawn(async move |this, cx| {
            loop {
                let result = cx.background_spawn(async { ports::list(false) }).await;
                let alive = this
                    .update(cx, |this, cx| {
                        match result {
                            Ok(entries) => {
                                this.entries = entries;
                                if this.message.as_ref().is_some_and(|(_, error)| *error) {
                                    this.message = None;
                                }
                            }
                            Err(e) => this.message = Some((e.to_string().into(), true)),
                        }
                        cx.notify();
                    })
                    .is_ok();
                if !alive {
                    break;
                }
                cx.background_executor().timer(REFRESH_EVERY).await;
            }
        }));
    }

    /// Refresca ya (F5), sin esperar al siguiente ciclo.
    fn refresh_now(&mut self, cx: &mut Context<Self>) {
        self.poll = None;
        self.set_visible(true, cx);
    }

    fn visible_entries(&self, cx: &Context<Self>) -> Vec<PortEntry> {
        let filter = self.filter.read(cx).value().trim().to_lowercase();
        self.entries
            .iter()
            .filter(|e| {
                filter.is_empty()
                    || e.port.to_string().starts_with(&filter)
                    || e.process.to_lowercase().contains(&filter)
            })
            .cloned()
            .collect()
    }

    /// Pregunta y, si el usuario confirma, cierra el proceso en segundo plano.
    fn confirm_kill(entry: PortEntry, window: &mut Window, cx: &mut Context<Self>) {
        let detail = if cfg!(windows) {
            "Se terminara de golpe: no tendra ocasion de guardar nada."
        } else {
            "Se le pedira que cierre (SIGTERM)."
        };
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!(
                "¿Cerrar {} (PID {}) que usa el puerto {}?",
                entry.process, entry.pid, entry.port
            ),
            Some(detail),
            &["Cerrar", "Cancelar"],
            cx,
        );
        cx.spawn(async move |this, cx| {
            if answer.await != Ok(0) {
                return;
            }
            let target = entry.clone();
            let result = cx
                .background_spawn(async move { ports::kill(&target, false) })
                .await;
            let message = match result {
                Ok(KillOutcome::Closed) => (
                    format!("Cerrado {} (PID {}): el puerto {} quedo libre.", entry.process, entry.pid, entry.port),
                    false,
                ),
                Ok(KillOutcome::StillRunning) => (
                    format!(
                        "{} (PID {}) sigue abierto. Para forzarlo: forja ports kill {} --pid {} --force",
                        entry.process, entry.pid, entry.port, entry.pid
                    ),
                    true,
                ),
                Err(e) => (e.to_string(), true),
            };
            this.update(cx, |this, cx| {
                this.message = Some((message.0.into(), message.1));
                this.refresh_now(cx);
            })
            .ok();
        })
        .detach();
    }
}

impl Render for PortsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let border = theme.border;
        let danger = theme.danger;
        let hover = theme.list_hover;
        let rows = self.visible_entries(cx);
        let total = self.entries.len();

        let header = div()
            .flex()
            .flex_row()
            .text_color(muted)
            .border_b_1()
            .border_color(border)
            .py(px(2.))
            .child(cell(70., "Puerto"))
            .child(cell(50., "Proto"))
            .child(cell(130., "Direccion"))
            .child(cell(70., "PID"))
            .child(cell(180., "Proceso"))
            .child(div().flex_1().min_w_0().child("Ejecutable"))
            .child(div().w(px(32.)));

        let body = div()
            .id("ports-rows")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .children(rows.into_iter().enumerate().map(|(ix, entry)| {
                let exe = entry
                    .exe
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default();
                let for_click = entry.clone();
                div()
                    .id(("port-row", ix))
                    .flex()
                    .flex_row()
                    .items_center()
                    .hover(move |s| s.bg(hover))
                    .child(cell(70., entry.port.to_string()))
                    .child(cell(50., entry.protocol.to_string()))
                    .child(cell(130., entry.address.to_string()))
                    .child(cell(70., entry.pid.to_string()))
                    .child(cell(180., entry.process.clone()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(muted)
                            .child(exe),
                    )
                    .child(
                        div().w(px(32.)).child(
                            Button::new(("kill-port", ix))
                                .ghost()
                                .xsmall()
                                .icon(IconName::Close)
                                .tooltip("Cerrar este proceso")
                                .on_click(cx.listener(move |_, _, window, cx| {
                                    Self::confirm_kill(for_click.clone(), window, cx);
                                })),
                        ),
                    )
            }));

        let footer = match &self.message {
            Some((text, true)) => div().text_color(danger).child(text.clone()),
            Some((text, false)) => div().child(text.clone()),
            None => div().text_color(muted).child(format!(
                "{total} puertos en escucha · se actualiza cada 3 s · F5 para refrescar"
            )),
        };

        div()
            .id("ports")
            .size_full()
            .flex()
            .flex_col()
            .p(px(6.))
            .gap(px(4.))
            .text_xs()
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                if event.keystroke.key == "f5" {
                    this.refresh_now(cx);
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .w(px(260.))
                    .child(Input::new(&self.filter).small().cleanable(true)),
            )
            .child(header)
            .child(body)
            .child(footer.truncate())
    }
}

fn cell(width: f32, text: impl Into<SharedString>) -> impl IntoElement {
    div()
        .w(px(width))
        .flex_none()
        .truncate()
        .px(px(4.))
        .child(text.into())
}
