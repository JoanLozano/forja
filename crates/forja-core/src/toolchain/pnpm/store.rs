//! Store de pnpm: que usar y como detectar si ya existe uno.
//!
//! Regla: si el usuario configuro un store en Forja, se usa. Si no, `pnpm` decide
//! (se respeta lo que ya existe). Solo si no existe ninguno se propone una
//! ubicacion, y el usuario la confirma una vez.

use std::path::{Path, PathBuf};
use std::process::Command;

use super::{Error, Result};
use crate::toolchain::node;

/// Situacion del store de pnpm.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreState {
    /// El usuario lo configuro en Forja: se pasa a `pnpm`.
    Configured(PathBuf),
    /// Ya existe en el equipo: `pnpm` lo usa solo, Forja no toca nada.
    Existing(PathBuf),
    /// No existe ninguno: esta es la ruta donde `pnpm` lo crearia por defecto.
    Missing(PathBuf),
}

/// Clasifica el store. `reported` es lo que dice `pnpm store path`.
#[must_use]
pub fn classify(
    configured: Option<PathBuf>,
    reported: PathBuf,
    exists: impl Fn(&Path) -> bool,
) -> StoreState {
    if let Some(path) = configured {
        StoreState::Configured(path)
    } else if exists(&reported) {
        StoreState::Existing(reported)
    } else {
        StoreState::Missing(reported)
    }
}

/// Ejecuta `pnpm store path` en `cwd` con el `node` indicado. No crea nada: solo
/// pregunta donde estaria el store.
///
/// # Errors
/// Error de E/S si no se puede ejecutar, o si `pnpm` falla o no responde una ruta.
pub fn query_store_path(node_binary: &Path, pnpm_script: &Path, cwd: &Path) -> Result<PathBuf> {
    let io = |source| {
        Error::Download(node::Error::Io {
            path: pnpm_script.to_owned(),
            source,
        })
    };
    let out = Command::new(node_binary)
        .arg(pnpm_script)
        .args(["store", "path"])
        .current_dir(cwd)
        .output()
        .map_err(io)?;
    if !out.status.success() {
        return Err(Error::Download(node::Error::Http(format!(
            "`pnpm store path` fallo: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ))));
    }
    parse_store_output(&String::from_utf8_lossy(&out.stdout)).ok_or_else(|| {
        Error::Download(node::Error::Http(
            "`pnpm store path` no devolvio una ruta".to_owned(),
        ))
    })
}

/// Quita el sufijo de version (`v10`, `v11`) que `pnpm` agrega al store: `store-dir`
/// espera la carpeta base, y `pnpm store path` devuelve la ruta con el sufijo.
#[must_use]
pub fn store_base(reported: &Path) -> PathBuf {
    match (
        reported.file_name().and_then(|n| n.to_str()),
        reported.parent(),
    ) {
        (Some(name), Some(parent))
            if name.len() > 1
                && name.starts_with('v')
                && name[1..].bytes().all(|b| b.is_ascii_digit()) =>
        {
            parent.to_owned()
        }
        _ => reported.to_owned(),
    }
}

/// Toma la ultima linea no vacia y exige que sea una ruta absoluta.
fn parse_store_output(text: &str) -> Option<PathBuf> {
    let line = text.lines().map(str::trim).rfind(|l| !l.is_empty())?;
    let path = PathBuf::from(line);
    path.is_absolute().then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    #[test]
    fn configured_store_wins_even_if_another_exists() {
        let s = classify(Some(p("/mi/store")), p("/otro"), |_| true);
        assert_eq!(s, StoreState::Configured(p("/mi/store")));
    }

    #[test]
    fn existing_store_is_respected() {
        assert_eq!(
            classify(None, p("/d/pnpm-store/v11"), |_| true),
            StoreState::Existing(p("/d/pnpm-store/v11"))
        );
    }

    #[test]
    fn missing_store_proposes_the_path_pnpm_would_use() {
        assert_eq!(
            classify(None, p("/d/pnpm-store/v11"), |_| false),
            StoreState::Missing(p("/d/pnpm-store/v11"))
        );
    }

    #[test]
    fn store_base_drops_only_the_version_suffix() {
        assert_eq!(
            store_base(Path::new("/d/pnpm-store/v11")),
            p("/d/pnpm-store")
        );
        assert_eq!(store_base(Path::new("/d/pnpm-store")), p("/d/pnpm-store"));
        assert_eq!(store_base(Path::new("/d/vite")), p("/d/vite"));
        assert_eq!(store_base(Path::new("/d/v")), p("/d/v"));
    }

    #[test]
    fn store_output_takes_last_absolute_line() {
        let abs = if cfg!(windows) {
            "C:\\s\\v11"
        } else {
            "/s/v11"
        };
        assert_eq!(
            parse_store_output(&format!("aviso raro\n{abs}\n\n")),
            Some(p(abs))
        );
        assert_eq!(parse_store_output("relativa/ruta\n"), None);
        assert_eq!(parse_store_output(""), None);
    }
}
