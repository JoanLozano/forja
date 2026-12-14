//! Lo que un repo declara sobre su toolchain: `.nvmrc`, `.node-version`,
//! `engines.node` y `packageManager`. Solo se lee; nunca se escribe en el repo.

use std::fs;
use std::path::{Path, PathBuf};

use node_semver::Range;
use serde::Deserialize;

/// Tope de tamaño de los archivos que se leen del repo.
const MAX_FILE_BYTES: u64 = 1024 * 1024;

/// Errores al leer las declaraciones de un repo.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// Un archivo de version no tiene un formato reconocido.
    #[error("no se entiende la version de Node en {path}: `{text}`")]
    BadVersion {
        /// Archivo afectado.
        path: PathBuf,
        /// Contenido relevante.
        text: String,
    },
    /// `package.json` no es JSON valido.
    #[error("package.json invalido en {path}: {source}")]
    BadJson {
        /// Archivo afectado.
        path: PathBuf,
        /// Error original.
        source: serde_json::Error,
    },
    /// Fallo de lectura.
    #[error("no se pudo leer {path}: {source}")]
    Io {
        /// Archivo afectado.
        path: PathBuf,
        /// Error original.
        source: std::io::Error,
    },
}

/// Resultado de este modulo.
pub type Result<T> = std::result::Result<T, Error>;

/// Version de Node pedida.
#[derive(Debug, Clone, PartialEq)]
pub enum NodeRequest {
    /// La ultima LTS (`lts/*`).
    Lts,
    /// Una LTS por nombre en clave (`lts/jod`), en minusculas.
    LtsNamed(String),
    /// La ultima version (`node`, `latest`, `stable`).
    Latest,
    /// Un rango semver con la semantica de npm (`22`, `>=18 <23`, `^20 || ^22`),
    /// con el texto original para mostrarlo tal cual.
    Range(String, Range),
}

impl std::fmt::Display for NodeRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Lts => f.write_str("lts/*"),
            Self::LtsNamed(n) => write!(f, "lts/{n}"),
            Self::Latest => f.write_str("latest"),
            Self::Range(text, _) => f.write_str(text),
        }
    }
}

/// La version pedida no se entiende.
#[derive(Debug, thiserror::Error)]
#[error(
    "version de Node no valida: `{0}` (use `lts`, `lts/jod`, `latest`, `22`, `22.11.0` o un rango como `>=18 <23`)"
)]
pub struct ParseRequestError(String);

impl std::str::FromStr for NodeRequest {
    type Err = ParseRequestError;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        parse_version_file(s).ok_or_else(|| ParseRequestError(s.to_owned()))
    }
}

/// Gestor de paquetes declarado en `packageManager`, como `pnpm@9.12.0`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageManager {
    /// Nombre (`pnpm`, `npm`, `yarn`...).
    pub name: String,
    /// Version exacta, sin el hash opcional.
    pub version: String,
}

/// Un valor y el archivo del que salio.
#[derive(Debug, Clone, PartialEq)]
pub struct Declared<T> {
    /// El valor.
    pub value: T,
    /// Archivo donde se declaro.
    pub source: PathBuf,
}

/// Declaraciones encontradas para un directorio.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Project {
    /// Raiz del repo (la carpeta con `.git`), si se encontro.
    pub root: Option<PathBuf>,
    /// Version de Node pedida.
    pub node: Option<Declared<NodeRequest>>,
    /// Gestor de paquetes pedido.
    pub package_manager: Option<Declared<PackageManager>>,
}

/// Interpreta el contenido de `.nvmrc` o `.node-version`.
///
/// Devuelve `None` si no hay una version que Forja entienda (`system`, `iojs`,
/// alias relativos como `lts/-1`...).
#[must_use]
pub fn parse_version_file(text: &str) -> Option<NodeRequest> {
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with('#'))?
        .to_ascii_lowercase();
    match line.as_str() {
        "lts" | "lts/*" => return Some(NodeRequest::Lts),
        "node" | "latest" | "stable" | "current" => return Some(NodeRequest::Latest),
        _ => {}
    }
    if let Some(name) = line.strip_prefix("lts/") {
        let valid = !name.is_empty() && name.bytes().all(|b| b.is_ascii_lowercase());
        return valid.then(|| NodeRequest::LtsNamed(name.to_owned()));
    }
    let version = line.strip_prefix('v').unwrap_or(&line);
    parse_range(version)
}

/// Interpreta un rango de `engines.node`.
#[must_use]
pub fn parse_range(text: &str) -> Option<NodeRequest> {
    let t = text.trim();
    if t.is_empty() {
        return None;
    }
    Range::parse(t)
        .ok()
        .map(|r| NodeRequest::Range(t.to_owned(), r))
}

/// Interpreta `packageManager`: `nombre@version` con hash opcional (`+sha512.`).
#[must_use]
pub fn parse_package_manager(text: &str) -> Option<PackageManager> {
    let (name, rest) = text.trim().split_once('@')?;
    let version = rest.split('+').next()?;
    let name_ok = !name.is_empty() && name.bytes().all(|b| b.is_ascii_lowercase());
    let version_ok = !version.is_empty()
        && version.starts_with(|c: char| c.is_ascii_digit())
        && version
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'));
    (name_ok && version_ok).then(|| PackageManager {
        name: name.to_owned(),
        version: version.to_owned(),
    })
}

#[derive(Deserialize, Default)]
struct PackageJson {
    #[serde(default)]
    engines: Option<Engines>,
    #[serde(default, rename = "packageManager")]
    package_manager: Option<String>,
}

#[derive(Deserialize)]
struct Engines {
    #[serde(default)]
    node: Option<String>,
}

fn read_small(path: &Path) -> Result<Option<String>> {
    let io = |source| Error::Io {
        path: path.to_owned(),
        source,
    };
    match fs::metadata(path) {
        Ok(m) if m.is_file() && m.len() <= MAX_FILE_BYTES => {
            fs::read_to_string(path).map(Some).map_err(io)
        }
        Ok(_) => Ok(None),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io(e)),
    }
}

fn node_from_dir(dir: &Path) -> Result<Option<Declared<NodeRequest>>> {
    for name in [".nvmrc", ".node-version"] {
        let path = dir.join(name);
        if let Some(text) = read_small(&path)? {
            let value = parse_version_file(&text).ok_or_else(|| Error::BadVersion {
                path: path.clone(),
                text: text.trim().to_owned(),
            })?;
            return Ok(Some(Declared {
                value,
                source: path,
            }));
        }
    }
    Ok(None)
}

fn package_json(dir: &Path) -> Result<Option<(PathBuf, PackageJson)>> {
    let path = dir.join("package.json");
    let Some(text) = read_small(&path)? else {
        return Ok(None);
    };
    let parsed = serde_json::from_str(&text).map_err(|source| Error::BadJson {
        path: path.clone(),
        source,
    })?;
    Ok(Some((path, parsed)))
}

/// Busca las declaraciones subiendo desde `start` hasta la raiz del repo
/// (la carpeta con `.git`) o la raiz del sistema. La declaracion mas cercana gana.
///
/// # Errors
/// [`Error::BadVersion`] o [`Error::BadJson`] si un archivo existe pero no se
/// entiende, y [`Error::Io`] ante fallos de lectura.
pub fn detect(start: &Path) -> Result<Project> {
    let start = std::path::absolute(start).map_err(|source| Error::Io {
        path: start.to_owned(),
        source,
    })?;
    let mut project = Project::default();
    for dir in start.ancestors() {
        if project.node.is_none() {
            project.node = node_from_dir(dir)?;
        }
        if let Some((path, pkg)) = package_json(dir)? {
            if project.node.is_none() {
                let range = pkg.engines.and_then(|e| e.node);
                if let Some(text) = range {
                    let value = parse_range(&text).ok_or_else(|| Error::BadVersion {
                        path: path.clone(),
                        text: text.clone(),
                    })?;
                    project.node = Some(Declared {
                        value,
                        source: path.clone(),
                    });
                }
            }
            if project.package_manager.is_none()
                && let Some(text) = pkg.package_manager
            {
                let value = parse_package_manager(&text).ok_or_else(|| Error::BadVersion {
                    path: path.clone(),
                    text,
                })?;
                project.package_manager = Some(Declared {
                    value,
                    source: path,
                });
            }
        }
        if dir.join(".git").exists() {
            project.root = Some(dir.to_owned());
            break;
        }
    }
    Ok(project)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_file_formats() {
        assert_eq!(parse_version_file("lts/*\n"), Some(NodeRequest::Lts));
        assert_eq!(
            parse_version_file("LTS/Jod"),
            Some(NodeRequest::LtsNamed("jod".into()))
        );
        assert_eq!(parse_version_file("node"), Some(NodeRequest::Latest));
        assert_eq!(
            parse_version_file("# comentario\n\nv22.11.0\n"),
            parse_range("22.11.0")
        );
        assert_eq!(parse_version_file("22"), parse_range("22"));
        for bad in [
            "",
            "system",
            "iojs",
            "lts/-1",
            "lts/",
            "basura!!",
            "# solo comentario",
        ] {
            assert_eq!(parse_version_file(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn engines_ranges_including_or() {
        for r in [">=18 <23", "^20 || ^22", "22.x", "*"] {
            assert!(parse_range(r).is_some(), "{r}");
        }
        assert_eq!(parse_range("  "), None);
        assert_eq!(parse_range("no es un rango"), None);
    }

    #[test]
    fn package_manager_field() {
        let pm = parse_package_manager("pnpm@9.12.0+sha512.abcdef").unwrap();
        assert_eq!((pm.name.as_str(), pm.version.as_str()), ("pnpm", "9.12.0"));
        assert_eq!(parse_package_manager("yarn@4.5.1").unwrap().name, "yarn");
        for bad in [
            "pnpm",
            "@9.0.0",
            "pnpm@",
            "PNPM@9",
            "pnpm@latest",
            "../x@1.0.0",
            "pnpm@9/../x",
        ] {
            assert_eq!(parse_package_manager(bad), None, "{bad:?}");
        }
    }

    fn write(dir: &Path, name: &str, body: &str) {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join(name), body).unwrap();
    }

    #[test]
    fn nearest_declaration_wins_and_stops_at_repo_root() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        let pkg = repo.join("packages").join("app");
        fs::create_dir_all(repo.join(".git")).unwrap();
        write(tmp.path(), ".nvmrc", "18"); // fuera del repo: no debe leerse
        write(&repo, ".nvmrc", "22");
        write(&pkg, "package.json", r#"{"engines":{"node":">=20"}}"#);
        write(&repo, "package.json", r#"{"packageManager":"pnpm@9.12.0"}"#);

        let p = detect(&pkg).unwrap();
        assert_eq!(p.root.as_deref(), Some(repo.as_path()));
        let node = p.node.unwrap();
        // El package.json del subpaquete esta mas cerca que el .nvmrc de la raiz.
        assert_eq!(node.source, pkg.join("package.json"));
        assert_eq!(node.value, parse_range(">=20").unwrap());
        let pm = p.package_manager.unwrap();
        assert_eq!(pm.value.version, "9.12.0");
        assert_eq!(pm.source, repo.join("package.json"));
    }

    #[test]
    fn nvmrc_beats_engines_in_the_same_folder() {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join(".git")).unwrap();
        write(tmp.path(), ".node-version", "20.1.0");
        write(tmp.path(), "package.json", r#"{"engines":{"node":"22"}}"#);
        let p = detect(tmp.path()).unwrap();
        assert_eq!(p.node.unwrap().value, parse_range("20.1.0").unwrap());
    }

    #[test]
    fn nothing_declared_gives_empty_project() {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join(".git")).unwrap();
        let p = detect(tmp.path()).unwrap();
        assert!(p.node.is_none() && p.package_manager.is_none());
    }

    #[test]
    fn broken_files_are_reported_not_ignored() {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join(".git")).unwrap();
        write(tmp.path(), ".nvmrc", "system");
        assert!(matches!(detect(tmp.path()), Err(Error::BadVersion { .. })));
        fs::remove_file(tmp.path().join(".nvmrc")).unwrap();
        write(tmp.path(), "package.json", "{ no es json");
        assert!(matches!(detect(tmp.path()), Err(Error::BadJson { .. })));
    }
}
