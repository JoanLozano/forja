# Forja (nombre provisional)

Editor de codigo y cliente de GitHub ligero, agentico y de codigo abierto, escrito en Rust.

## Decisiones tomadas

- 100% Rust nativo, muy poca RAM. Sin Electron ni Tauri.
- Licencia MIT. Codigo propio: no copiar codigo de proyectos GPL (por ejemplo fnm).
- `forja-core` no depende de ninguna interfaz; `forja-ui` se puede cambiar o forkear.
- Multicuenta de GitHub (al menos 3 cuentas), tokens solo en el llavero del sistema.
- Repos clonados en `~/work/<org>/<repo>` o `~/personal/<repo>` segun el perfil de la cuenta.
- Node y pnpm gestionados por la app con shims; la config personal va a nivel de usuario,
  nunca dentro de los repos. Si un repo declara `packageManager` o `engines`, se respeta.
- No modificar repos de trabajo sin aprobacion explicita.
- Agente por ACP (Agent Client Protocol). Acceso remoto queda para v0.2.
- UI con GPUI y el editor de `gpui-kit` (ver `docs/adr/0001-framework-ui.md`).

## Pendiente

- Node por defecto cuando el repo no declara version: LTS, preguntar o aplicar.

## Convenciones

- `cargo fmt`, `cargo clippy --workspace --all-targets` sin warnings y `cargo test --workspace` antes de cada commit.
- Un issue del Project por cambio; commits pequenos.
