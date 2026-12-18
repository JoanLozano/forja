//! Nucleo de Forja: toda la logica que no depende de una interfaz.
//!
//! Los modulos se agregan por fase (ver el Project del repo):
//! `accounts`, `repos`, `toolchain`, `workspace`, `ports`, `agent`.

pub mod accounts;
pub mod agent;
pub mod clone;
pub mod dirs;
pub mod ports;
pub mod repos;
pub mod terminal;
pub mod toolchain;
pub mod workspace;

/// Version del nucleo, tomada de `Cargo.toml`.
#[must_use]
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_is_semver_like() {
        let parts: Vec<&str> = version().split('.').collect();
        assert_eq!(parts.len(), 3);
        assert!(parts.iter().all(|p| p.parse::<u32>().is_ok()));
    }
}
