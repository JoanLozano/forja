# ADR 0002: agente por ACP con el adaptador de Claude Code

- Estado: **aceptada** (2026-12-18)
- Fecha: 2026-12-18
- Issue: #16 (cliente ACP para Claude Code)

## Contexto

Forja es un editor agentico: el agente (Claude Code en v0.1) trabaja sobre el repo
abierto y el usuario ve la conversacion, aprueba permisos y revisa los cambios. Ya se
decidio hablar con el agente por ACP (Agent Client Protocol, ver `CLAUDE.md`). Faltaba
decidir con que crate, que version del protocolo y como llega el agente a la maquina.

Claude Code no habla ACP por si mismo: hace falta un adaptador que lo envuelva.

## Decision

1. **Crate `agent-client-protocol` 5.x** (Apache-2.0, Rust 1.88) en `forja-core`, con
   las features `process` y `stdio`. No depende de tokio: lanza el proceso con
   `async-process` y sirve con cualquier ejecutor.
2. **ACP v1.** Es la version estable. La v2 esta en preview y cambia con frecuencia;
   se revisara cuando se congele.
3. **Adaptador `@agentclientprotocol/claude-agent-acp`** (npm, Apache-2.0), con la
   version fijada en el codigo y actualizada a mano, como `gpui-kit`. Los paquetes
   `@zed-industries/claude-code-acp` y `@zed-industries/claude-agent-acp` estan
   obsoletos.
4. **Instalacion gestionada por Forja**, a nivel de usuario:
   `<data_dir>/forja/agents/claude-agent-acp/<version>`, con el Node 22 o superior que
   gestiona Forja y el `npm` que trae ese Node. Nunca dentro de un repo, sin tocar el
   `PATH` ni el store de pnpm. La instalacion siempre la aprueba el usuario.
5. **El CLI de Claude lo trae el adaptador** (el Agent SDK lo baja como dependencia
   opcional por plataforma). No se usa el `claude` que el usuario tenga instalado: el
   adaptador exige 2.1.327 o mas para un CLI externo. El login es el de siempre
   (`~/.claude`).
6. **Escape:** `[agent] command = "..."` en la config de usuario sustituye el comando
   del adaptador (por ejemplo el ejecutable standalone de sus releases).
7. **Forja ofrece `fs.readTextFile` y `fs.writeTextFile`**: lo que un agente escriba por
   ahi pasa por la escritura segura de Forja (solo dentro de la carpeta abierta). El
   adaptador de Claude, en la practica, escribe con su propio CLI; por eso los cambios de
   la sesion salen de los diffs de las herramientas y las pestanas abiertas se comparan
   con el disco cuando termina una herramienta. La terminal del agente (`terminal/*`)
   queda fuera de v0.1: el adaptador ejecuta los comandos por su cuenta.
8. **Ningun permiso se aprueba solo.** Cada `session/request_permission` se muestra al
   usuario con sus opciones. Si no hay a quien preguntar (CLI sin terminal), se deniega.
   Si la sesion empieza en un modo que decide por su cuenta (Claude Code arranca en
   `auto` cuando el usuario no fija `defaultMode`), Forja la pasa a `default` ("Manual")
   con `session/set_mode` antes de aceptar mensajes; si no puede, cierra la sesion.
9. **Login:** `forja agent login` (y el boton del panel, que lo escribe en la terminal)
   ejecuta el login del CLI que trae el adaptador (`--cli auth login`). Forja nunca ve
   las credenciales.

## Consecuencias

- **Memoria:** el adaptador es un proceso Node mas el CLI de Claude, fuera de la RAM de
  `forja-ui`. Solo se lanza al abrir el panel del agente.
- **Requisitos:** la primera vez se descargan Node (si no hay uno 22+) y el adaptador
  con su CLI (unos cientos de MB en disco).
- **Licencias:** `agent-client-protocol` y el adaptador son Apache-2.0, compatibles con
  un proyecto MIT. El CLI de Claude tiene licencia propia de Anthropic: Forja no lo
  redistribuye, lo descarga npm en la maquina del usuario.
- **Otros agentes:** el cliente es ACP generico; anadir otro agente es otro comando.

## Alternativas descartadas

- **Ejecutable standalone del adaptador:** no necesita Node, pero obliga a descargar y
  verificar archivos de GitHub por plataforma. Queda como escape por config.
- **pnpm para instalar el adaptador:** usaria el store del usuario, que Forja no debe
  tocar; `npm` en una carpeta propia es mas simple y aislado.
- **Usar el `claude` del usuario:** depende de una version que Forja no controla.
- **Hablar con Claude Code por su modo `stream-json`:** protocolo propio y sin
  estandar; ACP sirve tambien para otros agentes.
