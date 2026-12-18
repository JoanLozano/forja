//! Gramaticas que `gpui-kit` no trae y Forja registra al arrancar.

use gpui_kit::component::highlighter::{LanguageConfig, LanguageRegistry};

/// Lenguajes que el Dockerfile puede inyectar (RUN en bash, heredocs de
/// COPY en JSON, YAML o TOML) y que ya estan registrados.
const DOCKERFILE_INJECTIONS: [&str; 4] = ["bash", "json", "yaml", "toml"];

/// Registra las gramaticas extra en el registro global del editor.
pub(crate) fn register() {
    let dockerfile = LanguageConfig::new(
        forja_core::workspace::Language::Dockerfile.id(),
        tree_sitter::Language::new(tree_sitter_containerfile::LANGUAGE),
        DOCKERFILE_INJECTIONS.iter().map(|&l| l.into()).collect(),
        tree_sitter_containerfile::HIGHLIGHTS_QUERY,
        tree_sitter_containerfile::INJECTIONS_QUERY,
        "",
    );
    LanguageRegistry::singleton().register(dockerfile.name.as_ref(), &dockerfile);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dockerfile_queda_registrado() {
        register();
        let config = LanguageRegistry::singleton()
            .language("dockerfile")
            .expect("dockerfile registrado");
        assert!(config.has_grammar());
    }

    #[test]
    fn la_consulta_de_resaltado_compila_con_la_gramatica() {
        let language = tree_sitter::Language::new(tree_sitter_containerfile::LANGUAGE);
        tree_sitter::Query::new(&language, tree_sitter_containerfile::HIGHLIGHTS_QUERY)
            .expect("consulta de resaltado valida");
    }

    #[test]
    fn inyecciones_disponibles() {
        let registry = LanguageRegistry::singleton();
        for name in DOCKERFILE_INJECTIONS {
            assert!(registry.language(name).is_some(), "falta {name}");
        }
    }
}
