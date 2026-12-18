//! Lenguaje de un archivo segun su nombre, para el resaltado de sintaxis.

use std::path::Path;

/// Lenguajes que el editor sabe resaltar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Language {
    /// Bash y otros shells POSIX.
    Bash,
    /// CSS (tambien SCSS, con la gramatica de CSS).
    Css,
    /// Dockerfile y Containerfile.
    Dockerfile,
    /// HTML.
    Html,
    /// JavaScript, incluido JSX.
    JavaScript,
    /// JSON y JSONC.
    Json,
    /// Markdown.
    Markdown,
    /// Python.
    Python,
    /// Rust.
    Rust,
    /// TOML.
    Toml,
    /// TypeScript con JSX.
    Tsx,
    /// TypeScript.
    TypeScript,
    /// YAML.
    Yaml,
}

impl Language {
    /// Detecta el lenguaje por el nombre del archivo. `None` si es texto plano
    /// o un tipo que no se resalta.
    #[must_use]
    pub fn from_path(path: &Path) -> Option<Self> {
        let name = path.file_name()?.to_str()?.to_ascii_lowercase();
        if let Some(language) = Self::from_file_name(&name) {
            return Some(language);
        }
        let extension = Path::new(&name).extension()?.to_str()?;
        Self::from_extension(extension)
    }

    /// Archivos que se reconocen por el nombre completo, no por la extension.
    fn from_file_name(name: &str) -> Option<Self> {
        let docker = ["dockerfile", "containerfile"];
        if docker.contains(&name) || docker.iter().any(|d| name.starts_with(&format!("{d}."))) {
            return Some(Self::Dockerfile);
        }
        match name {
            ".bashrc" | ".bash_profile" | ".profile" | ".zshrc" => Some(Self::Bash),
            "cargo.lock" => Some(Self::Toml),
            _ => None,
        }
    }

    fn from_extension(extension: &str) -> Option<Self> {
        Some(match extension {
            "sh" | "bash" | "zsh" => Self::Bash,
            "css" | "scss" => Self::Css,
            "dockerfile" | "containerfile" => Self::Dockerfile,
            "html" | "htm" => Self::Html,
            "js" | "mjs" | "cjs" | "jsx" => Self::JavaScript,
            "json" | "jsonc" => Self::Json,
            "md" | "markdown" => Self::Markdown,
            "py" | "pyi" => Self::Python,
            "rs" => Self::Rust,
            "toml" => Self::Toml,
            "tsx" => Self::Tsx,
            "ts" | "mts" | "cts" => Self::TypeScript,
            "yaml" | "yml" => Self::Yaml,
            _ => return None,
        })
    }

    /// Identificador estable en minusculas (`"typescript"`), el que usan las
    /// gramaticas de tree-sitter.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Bash => "bash",
            Self::Css => "css",
            Self::Dockerfile => "dockerfile",
            Self::Html => "html",
            Self::JavaScript => "javascript",
            Self::Json => "json",
            Self::Markdown => "markdown",
            Self::Python => "python",
            Self::Rust => "rust",
            Self::Toml => "toml",
            Self::Tsx => "tsx",
            Self::TypeScript => "typescript",
            Self::Yaml => "yaml",
        }
    }

    /// Nombre para mostrar al usuario (`"TypeScript"`).
    #[must_use]
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Bash => "Bash",
            Self::Css => "CSS",
            Self::Dockerfile => "Dockerfile",
            Self::Html => "HTML",
            Self::JavaScript => "JavaScript",
            Self::Json => "JSON",
            Self::Markdown => "Markdown",
            Self::Python => "Python",
            Self::Rust => "Rust",
            Self::Toml => "TOML",
            Self::Tsx => "TSX",
            Self::TypeScript => "TypeScript",
            Self::Yaml => "YAML",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn detect(name: &str) -> Option<Language> {
        Language::from_path(Path::new(name))
    }

    #[test]
    fn lenguajes_minimos_del_issue() {
        assert_eq!(detect("src/app.ts"), Some(Language::TypeScript));
        assert_eq!(detect("index.js"), Some(Language::JavaScript));
        assert_eq!(detect("package.json"), Some(Language::Json));
        assert_eq!(detect("index.html"), Some(Language::Html));
        assert_eq!(detect("style.css"), Some(Language::Css));
        assert_eq!(detect("main.rs"), Some(Language::Rust));
        assert_eq!(detect("script.py"), Some(Language::Python));
        assert_eq!(detect("ci.yml"), Some(Language::Yaml));
        assert_eq!(detect("Dockerfile"), Some(Language::Dockerfile));
    }

    #[test]
    fn variantes_de_extension() {
        assert_eq!(detect("a.mts"), Some(Language::TypeScript));
        assert_eq!(detect("a.cts"), Some(Language::TypeScript));
        assert_eq!(detect("a.tsx"), Some(Language::Tsx));
        assert_eq!(detect("a.mjs"), Some(Language::JavaScript));
        assert_eq!(detect("a.cjs"), Some(Language::JavaScript));
        assert_eq!(detect("a.jsx"), Some(Language::JavaScript));
        assert_eq!(detect("tsconfig.jsonc"), Some(Language::Json));
        assert_eq!(detect("a.htm"), Some(Language::Html));
        assert_eq!(detect("a.scss"), Some(Language::Css));
        assert_eq!(detect("a.pyi"), Some(Language::Python));
        assert_eq!(detect("a.yaml"), Some(Language::Yaml));
        assert_eq!(detect("Cargo.toml"), Some(Language::Toml));
        assert_eq!(detect("Cargo.lock"), Some(Language::Toml));
        assert_eq!(detect("README.md"), Some(Language::Markdown));
        assert_eq!(detect("build.sh"), Some(Language::Bash));
    }

    #[test]
    fn mayusculas_no_importan() {
        assert_eq!(detect("MAIN.RS"), Some(Language::Rust));
        assert_eq!(detect("dockerfile"), Some(Language::Dockerfile));
    }

    #[test]
    fn dockerfile_con_sufijo_o_extension() {
        assert_eq!(detect("Dockerfile.dev"), Some(Language::Dockerfile));
        assert_eq!(detect("docker/Containerfile"), Some(Language::Dockerfile));
        assert_eq!(detect("api.dockerfile"), Some(Language::Dockerfile));
        assert_eq!(detect("Dockerfiles"), None);
    }

    #[test]
    fn texto_plano_sin_lenguaje() {
        assert_eq!(detect("notas.txt"), None);
        assert_eq!(detect("LICENSE"), None);
        assert_eq!(detect(".gitignore"), None);
        assert_eq!(detect(""), None);
    }

    #[test]
    fn ids_y_nombres() {
        assert_eq!(Language::TypeScript.id(), "typescript");
        assert_eq!(Language::TypeScript.display_name(), "TypeScript");
        assert_eq!(Language::Dockerfile.id(), "dockerfile");
    }
}
