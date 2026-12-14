//! Clonado con gitoxide (`gix`), sin depender de tener `git` instalado.

use std::fs;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use secrecy::{ExposeSecret, SecretString};

use super::{Error, Result};

/// Etapas del clonado, para informar el progreso.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// Descargando los objetos del repo.
    Fetching,
    /// Extrayendo los archivos de la rama por defecto.
    CheckingOut,
}

fn git_err(e: &dyn std::error::Error) -> Error {
    Error::Git(e.to_string())
}

/// Falla si `dest` existe y tiene contenido. Nunca se clona encima de algo.
fn ensure_free(dest: &Path) -> Result<()> {
    let io = |source| Error::Io {
        path: dest.to_owned(),
        source,
    };
    match fs::read_dir(dest) {
        Ok(mut entries) => {
            if entries.next().is_some() {
                Err(Error::DestinationNotEmpty(dest.to_owned()))
            } else {
                Ok(())
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        // Existe pero no es una carpeta: tampoco se toca.
        Err(_) if dest.exists() => Err(Error::DestinationNotEmpty(dest.to_owned())),
        Err(e) => Err(io(e)),
    }
}

/// Clona `url` en `dest`. Si falla a medias, `gix` limpia lo que creo.
///
/// Con `token` se autentica por cabecera HTTP **solo en memoria**: no se
/// escribe en la URL ni en `.git/config`. Solo se acepta con URLs de
/// `https://github.com/`.
///
/// Es bloqueante: llamarla desde un contexto async con `spawn_blocking`.
///
/// # Errors
/// [`Error::DestinationNotEmpty`] si el destino tiene contenido,
/// [`Error::UntrustedHost`] si se da token con una URL que no es de GitHub,
/// y [`Error::Git`] o [`Error::Io`] ante fallos de red o disco.
pub fn clone_repo(
    url: &str,
    dest: &Path,
    token: Option<&SecretString>,
    mut on_stage: impl FnMut(Stage),
) -> Result<()> {
    if token.is_some() && !url.starts_with("https://github.com/") {
        return Err(Error::UntrustedHost(url.to_owned()));
    }
    ensure_free(dest)?;
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|source| Error::Io {
            path: parent.to_owned(),
            source,
        })?;
    }

    let mut prepare = gix::prepare_clone(url, dest).map_err(|e| git_err(&e))?;
    if let Some(token) = token {
        let credentials = STANDARD.encode(format!("x-access-token:{}", token.expose_secret()));
        prepare = prepare.with_in_memory_config_overrides([format!(
            "http.extraHeader=Authorization: Basic {credentials}"
        )]);
    }

    let interrupt = AtomicBool::new(false);
    on_stage(Stage::Fetching);
    let (mut checkout, _) = prepare
        .fetch_then_checkout(gix::progress::Discard, &interrupt)
        .map_err(|e| git_err(&e))?;
    on_stage(Stage::CheckingOut);
    checkout
        .main_worktree(gix::progress::Discard, &interrupt)
        .map_err(|e| git_err(&e))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

    fn git(dir: &Path, args: &[&str]) {
        let status = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args(args)
            .current_dir(dir)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    }

    fn source_repo(root: &Path) -> std::path::PathBuf {
        let src = root.join("origen");
        fs::create_dir_all(&src).unwrap();
        git(&src, &["init", "-q", "-b", "main"]);
        fs::write(src.join("hola.txt"), "hola").unwrap();
        git(&src, &["add", "."]);
        git(&src, &["commit", "-q", "-m", "inicial"]);
        src
    }

    #[test]
    fn clones_a_local_repo_and_reports_stages() {
        let tmp = tempfile::tempdir().unwrap();
        let src = source_repo(tmp.path());
        let dest = tmp.path().join("work").join("org").join("repo");
        let mut stages = Vec::new();
        clone_repo(src.to_str().unwrap(), &dest, None, |s| stages.push(s)).unwrap();
        assert_eq!(fs::read_to_string(dest.join("hola.txt")).unwrap(), "hola");
        assert!(dest.join(".git").exists());
        assert_eq!(stages, [Stage::Fetching, Stage::CheckingOut]);
    }

    #[test]
    fn never_touches_a_non_empty_destination() {
        let tmp = tempfile::tempdir().unwrap();
        let src = source_repo(tmp.path());
        let dest = tmp.path().join("ocupado");
        fs::create_dir_all(&dest).unwrap();
        fs::write(dest.join("mio.txt"), "no tocar").unwrap();
        let err = clone_repo(src.to_str().unwrap(), &dest, None, |_| {}).unwrap_err();
        assert!(matches!(err, Error::DestinationNotEmpty(_)));
        assert_eq!(
            fs::read_to_string(dest.join("mio.txt")).unwrap(),
            "no tocar"
        );
    }

    #[test]
    fn empty_existing_destination_is_allowed() {
        let tmp = tempfile::tempdir().unwrap();
        let src = source_repo(tmp.path());
        let dest = tmp.path().join("vacio");
        fs::create_dir_all(&dest).unwrap();
        clone_repo(src.to_str().unwrap(), &dest, None, |_| {}).unwrap();
        assert!(dest.join("hola.txt").exists());
    }

    #[test]
    fn token_is_refused_for_non_github_urls() {
        let tmp = tempfile::tempdir().unwrap();
        let token = SecretString::from("gho_x".to_owned());
        for url in [
            "http://github.com/a/b.git",
            "https://evil.example/a/b.git",
            "https://github.com.evil.io/a/b",
        ] {
            let err = clone_repo(url, &tmp.path().join("d"), Some(&token), |_| {}).unwrap_err();
            assert!(matches!(err, Error::UntrustedHost(_)), "{url}");
        }
        assert!(!tmp.path().join("d").exists());
    }
}
