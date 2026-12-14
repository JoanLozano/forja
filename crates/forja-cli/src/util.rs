//! Utilidades compartidas por los comandos.

pub(crate) type AnyResult<T> = Result<T, Box<dyn std::error::Error>>;

/// Pregunta en la terminal; devuelve la respuesta sin espacios (vacia = Enter).
pub(crate) fn ask(prompt: &str) -> AnyResult<String> {
    use std::io::Write as _;
    print!("{prompt}");
    std::io::stdout().flush()?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    Ok(line.trim().to_owned())
}
