//! Interfaz grafica de Forja: `forja-ui [ruta]` abre la carpeta indicada o la actual.

use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let root = match std::env::args_os().nth(1) {
        Some(arg) => std::path::absolute(PathBuf::from(arg)),
        None => std::env::current_dir(),
    };
    let root = match root {
        Ok(root) => root,
        Err(e) => {
            eprintln!("forja-ui: ruta no valida: {e}");
            return ExitCode::FAILURE;
        }
    };
    match forja_ui::run(root) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("forja-ui: {e}");
            ExitCode::FAILURE
        }
    }
}
