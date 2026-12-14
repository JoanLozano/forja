//! Binario `forja`: interfaz de linea de comandos.

use clap::{Parser, Subcommand};

/// Editor y cliente de GitHub ligero, agentico y de codigo abierto.
#[derive(Parser)]
#[command(name = "forja", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Muestra la version del nucleo.
    Version,
}

fn main() {
    let cli = Cli::parse();
    match cli.command {
        Some(Command::Version) | None => println!("forja {}", forja_core::version()),
    }
}
