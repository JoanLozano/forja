//! Modelo de la conversacion con el agente, independiente del protocolo y de la UI.
//!
//! La sesion traduce los mensajes ACP a [`Update`] y el [`Transcript`] los aplica.
//! Asi la UI y la CLI dibujan siempre lo mismo y la logica se prueba sin agente.

use std::path::PathBuf;

/// Tipo de herramienta que usa el agente.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolKind {
    /// Leer archivos o datos.
    Read,
    /// Modificar archivos.
    Edit,
    /// Borrar archivos.
    Delete,
    /// Mover o renombrar.
    Move,
    /// Buscar.
    Search,
    /// Ejecutar comandos.
    Execute,
    /// Razonamiento interno.
    Think,
    /// Descargar de la red.
    Fetch,
    /// Cualquier otra.
    Other,
}

impl ToolKind {
    /// Nombre corto para mostrar.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Read => "Leer",
            Self::Edit => "Editar",
            Self::Delete => "Borrar",
            Self::Move => "Mover",
            Self::Search => "Buscar",
            Self::Execute => "Ejecutar",
            Self::Think => "Pensar",
            Self::Fetch => "Descargar",
            Self::Other => "Herramienta",
        }
    }
}

/// Estado de una herramienta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolStatus {
    /// Aun no empezo (por ejemplo, esperando permiso).
    Pending,
    /// En curso.
    InProgress,
    /// Termino bien.
    Completed,
    /// Fallo o se rechazo.
    Failed,
}

impl ToolStatus {
    /// Nombre corto para mostrar.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Pending => "pendiente",
            Self::InProgress => "en curso",
            Self::Completed => "hecho",
            Self::Failed => "fallo",
        }
    }
}

/// Cambio propuesto o hecho sobre un archivo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileDiff {
    /// Archivo.
    pub path: PathBuf,
    /// Texto anterior; `None` si el archivo es nuevo.
    pub old_text: Option<String>,
    /// Texto nuevo.
    pub new_text: String,
}

/// Estado de un paso del plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanStatus {
    /// Pendiente.
    Pending,
    /// En curso.
    InProgress,
    /// Hecho.
    Completed,
}

/// Paso del plan del agente.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanItem {
    /// Descripcion.
    pub content: String,
    /// Estado.
    pub status: PlanStatus,
}

/// Datos de una herramienta; en una actualizacion, `None` es "sin cambios".
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolPatch {
    /// Titulo legible ("Editar src/main.rs").
    pub title: Option<String>,
    /// Tipo.
    pub kind: Option<ToolKind>,
    /// Estado.
    pub status: Option<ToolStatus>,
    /// Salida o descripcion en texto.
    pub text: Option<String>,
    /// Cambios de archivos.
    pub diffs: Option<Vec<FileDiff>>,
    /// Archivos que toca.
    pub locations: Option<Vec<PathBuf>>,
}

/// Algo que paso en la sesion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Update {
    /// Fragmento de la respuesta del agente.
    AgentText(String),
    /// Fragmento del razonamiento del agente.
    Thought(String),
    /// Fragmento de un mensaje del usuario (al reproducir una sesion).
    UserText(String),
    /// Nueva herramienta.
    ToolStarted {
        /// Identificador de la herramienta en la sesion.
        id: String,
        /// Datos iniciales.
        patch: ToolPatch,
    },
    /// Cambios en una herramienta ya anunciada.
    ToolUpdated {
        /// Identificador de la herramienta en la sesion.
        id: String,
        /// Campos que cambian.
        patch: ToolPatch,
    },
    /// Plan completo (sustituye al anterior).
    Plan(Vec<PlanItem>),
    /// Aviso del agente.
    Notice(String),
}

/// Herramienta en la conversacion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolEntry {
    /// Identificador en la sesion.
    pub id: String,
    /// Titulo legible.
    pub title: String,
    /// Tipo.
    pub kind: ToolKind,
    /// Estado.
    pub status: ToolStatus,
    /// Salida o descripcion en texto.
    pub text: String,
    /// Cambios de archivos.
    pub diffs: Vec<FileDiff>,
    /// Archivos que toca.
    pub locations: Vec<PathBuf>,
}

impl ToolEntry {
    fn new(id: String, patch: ToolPatch) -> Self {
        let mut entry = Self {
            id,
            title: String::new(),
            kind: ToolKind::Other,
            status: ToolStatus::Pending,
            text: String::new(),
            diffs: Vec::new(),
            locations: Vec::new(),
        };
        entry.apply(patch);
        entry
    }

    fn apply(&mut self, patch: ToolPatch) {
        if let Some(title) = patch.title {
            self.title = title;
        }
        if let Some(kind) = patch.kind {
            self.kind = kind;
        }
        if let Some(status) = patch.status {
            self.status = status;
        }
        if let Some(text) = patch.text {
            self.text = text;
        }
        if let Some(diffs) = patch.diffs {
            self.diffs = diffs;
        }
        if let Some(locations) = patch.locations {
            self.locations = locations;
        }
    }
}

/// Elemento de la conversacion, en orden.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    /// Mensaje del usuario.
    User(String),
    /// Respuesta del agente (se va completando por fragmentos).
    Agent(String),
    /// Razonamiento del agente.
    Thought(String),
    /// Herramienta.
    Tool(ToolEntry),
    /// Plan.
    Plan(Vec<PlanItem>),
    /// Aviso del agente o de Forja.
    Notice(String),
}

/// Conversacion completa de una sesion.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Transcript {
    entries: Vec<Entry>,
}

impl Transcript {
    /// Conversacion vacia.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Elementos en orden.
    #[must_use]
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Anade un mensaje del usuario.
    pub fn push_user(&mut self, text: impl Into<String>) {
        self.entries.push(Entry::User(text.into()));
    }

    /// Anade un aviso.
    pub fn push_notice(&mut self, text: impl Into<String>) {
        self.entries.push(Entry::Notice(text.into()));
    }

    /// Herramienta por identificador.
    #[must_use]
    pub fn tool(&self, id: &str) -> Option<&ToolEntry> {
        self.entries.iter().rev().find_map(|e| match e {
            Entry::Tool(tool) if tool.id == id => Some(tool),
            _ => None,
        })
    }

    fn tool_mut(&mut self, id: &str) -> Option<&mut ToolEntry> {
        self.entries.iter_mut().rev().find_map(|e| match e {
            Entry::Tool(tool) if tool.id == id => Some(tool),
            _ => None,
        })
    }

    /// Aplica una actualizacion. Los fragmentos de texto seguidos se unen.
    pub fn apply(&mut self, update: Update) {
        match update {
            Update::AgentText(text) => match self.entries.last_mut() {
                Some(Entry::Agent(current)) => current.push_str(&text),
                _ => self.entries.push(Entry::Agent(text)),
            },
            Update::Thought(text) => match self.entries.last_mut() {
                Some(Entry::Thought(current)) => current.push_str(&text),
                _ => self.entries.push(Entry::Thought(text)),
            },
            Update::UserText(text) => match self.entries.last_mut() {
                Some(Entry::User(current)) => current.push_str(&text),
                _ => self.entries.push(Entry::User(text)),
            },
            // Una actualizacion sin anuncio previo tambien crea la herramienta.
            Update::ToolStarted { id, patch } | Update::ToolUpdated { id, patch } => {
                match self.tool_mut(&id) {
                    Some(tool) => tool.apply(patch),
                    None => self.entries.push(Entry::Tool(ToolEntry::new(id, patch))),
                }
            }
            Update::Plan(items) => {
                if let Some(Entry::Plan(current)) = self
                    .entries
                    .iter_mut()
                    .rev()
                    .find(|e| matches!(e, Entry::Plan(_)))
                {
                    *current = items;
                } else {
                    self.entries.push(Entry::Plan(items));
                }
            }
            Update::Notice(text) => self.entries.push(Entry::Notice(text)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn started(id: &str, title: &str) -> Update {
        Update::ToolStarted {
            id: id.to_owned(),
            patch: ToolPatch {
                title: Some(title.to_owned()),
                kind: Some(ToolKind::Edit),
                ..ToolPatch::default()
            },
        }
    }

    #[test]
    fn fragmentos_seguidos_se_unen() {
        let mut t = Transcript::new();
        t.push_user("hola");
        t.apply(Update::AgentText("Buenas, ".into()));
        t.apply(Update::AgentText("¿que tal?".into()));
        assert_eq!(
            t.entries(),
            [
                Entry::User("hola".into()),
                Entry::Agent("Buenas, ¿que tal?".into())
            ]
        );
    }

    #[test]
    fn el_pensamiento_corta_la_respuesta() {
        let mut t = Transcript::new();
        t.apply(Update::AgentText("a".into()));
        t.apply(Update::Thought("pienso".into()));
        t.apply(Update::AgentText("b".into()));
        assert_eq!(t.entries().len(), 3);
        assert_eq!(t.entries()[2], Entry::Agent("b".into()));
    }

    #[test]
    fn herramienta_se_actualiza_por_id() {
        let mut t = Transcript::new();
        t.apply(started("t1", "Editar main.rs"));
        t.apply(Update::AgentText("sigo".into()));
        t.apply(Update::ToolUpdated {
            id: "t1".into(),
            patch: ToolPatch {
                status: Some(ToolStatus::Completed),
                diffs: Some(vec![FileDiff {
                    path: "main.rs".into(),
                    old_text: Some("a".into()),
                    new_text: "b".into(),
                }]),
                ..ToolPatch::default()
            },
        });
        let tool = t.tool("t1").unwrap();
        assert_eq!(tool.title, "Editar main.rs");
        assert_eq!(tool.kind, ToolKind::Edit);
        assert_eq!(tool.status, ToolStatus::Completed);
        assert_eq!(tool.diffs.len(), 1);
        assert_eq!(t.entries().len(), 2);
    }

    #[test]
    fn actualizacion_sin_anuncio_crea_la_herramienta() {
        let mut t = Transcript::new();
        t.apply(Update::ToolUpdated {
            id: "x".into(),
            patch: ToolPatch {
                status: Some(ToolStatus::InProgress),
                ..ToolPatch::default()
            },
        });
        let tool = t.tool("x").unwrap();
        assert_eq!(tool.status, ToolStatus::InProgress);
        assert_eq!(tool.kind, ToolKind::Other);
    }

    #[test]
    fn el_plan_se_sustituye() {
        let mut t = Transcript::new();
        let item = |s: &str, status| PlanItem {
            content: s.into(),
            status,
        };
        t.apply(Update::Plan(vec![item("a", PlanStatus::Pending)]));
        t.apply(Update::AgentText("x".into()));
        t.apply(Update::Plan(vec![
            item("a", PlanStatus::Completed),
            item("b", PlanStatus::InProgress),
        ]));
        let plans: Vec<_> = t
            .entries()
            .iter()
            .filter(|e| matches!(e, Entry::Plan(_)))
            .collect();
        assert_eq!(plans.len(), 1);
        assert!(matches!(plans[0], Entry::Plan(items) if items.len() == 2));
    }

    #[test]
    fn avisos_y_etiquetas() {
        let mut t = Transcript::new();
        t.push_notice("sin conexion");
        assert_eq!(t.entries(), [Entry::Notice("sin conexion".into())]);
        assert_eq!(ToolKind::Execute.label(), "Ejecutar");
        assert_eq!(ToolStatus::Failed.label(), "fallo");
    }
}
