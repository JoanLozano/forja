# ADR 0001: framework de UI para `forja-ui`

- Estado: **propuesta** (pendiente de aprobacion; `CLAUDE.md` no se cambia hasta entonces)
- Fecha: 2026-12-14
- Issue: #10 (spike GPUI frente a egui)
- Evidencia: `spikes/egui`, `spikes/gpui`, `spikes/measure.ps1`

## Contexto

Forja es 100% Rust nativo y debe usar muy poca RAM. El corazon de la UI es un editor
de codigo: tiene que abrir archivos grandes sin bloquearse. `forja-core` no depende de
la UI y `forja-ui` debe poder cambiarse.

Se compararon dos opciones con el mismo prototipo: ventana con arbol de archivos y area
de edicion, con un modo de medicion que se desplaza en cada fotograma e inserta un
caracter cada 100 ms.

- **egui/eframe 0.38**, con su `TextEdit` en modo codigo. Se midio con el renderizador
  por defecto (`wgpu` y fuentes del sistema) y con una variante ligera (`glow`, solo
  fuentes incluidas).
- **GPUI 0.3.0** con `gpui-kit` 1.0.0 (Longbridge), que aporta el editor de codigo
  (rope, resaltado con Tree-sitter, pensado para 200 000 lineas). GPUI por si solo no
  trae editor; el de Zed no se puede usar porque es GPL.

## Datos medidos

Equipo: Windows 11 de este proyecto, binarios `release` (`lto = "thin"`, `strip`).
Memoria con `spikes/measure.ps1` (muestreo cada 100 ms; "privada" es la memoria
comprometida del proceso). Archivos de prueba: `medio.rs` (10 000 lineas, 1 MB) y
`grande.rs` (200 000 lineas, 20 MB), con `ñ` y acentos.

| Medida | egui (wgpu) | egui (glow) | GPUI + gpui-kit |
| --- | --- | --- | --- |
| Binario release | 13,3 MB | 6,6 MB | 23,3 MB |
| RAM en reposo, sin archivo (WS / privada) | 200 / 411 MB | 126 / 193 MB | **76 / 100 MB** |
| RAM con 10 000 lineas abiertas | 396 / 612 MB | 315 / 368 MB | **83 / 107 MB** |
| RAM con 200 000 lineas abiertas | 2 a 4 GB | 2 a 4 GB | **123 / 151 MB** |
| Primer fotograma | 1,0 a 1,3 s | 0,45 a 0,58 s | 0,73 a 0,90 s |
| Scroll + escritura, 10 000 lineas | 131 fps | 132 fps | **144 fps** |
| Scroll + escritura, 200 000 lineas | **3,6 fps** (233 ms por fotograma) | **3,6 fps** | **143 fps** |
| Compilacion release en frio | ~2,5 min | ~2,5 min | ~7,4 min |
| Release incremental (tocar `main.rs`) | 26 s | 26 s | 1 min 44 s |
| Debug incremental | 4 s | 4 s | 14 s |
| Crates en `Cargo.lock` | 395 | 395 | 802 |
| Lineas del prototipo | 179 | 179 | 227 |

Que la insercion ocurrio se comprobo con la longitud final del texto: egui 1 MB +133,
GPUI 1 MB +144; con 20 MB egui solo +55 (un caracter por fotograma) y GPUI +143.

### Interpretacion

- El `TextEdit` de egui maqueta el texto entero como un unico bloque. Va bien hasta unos
  pocos MB, pero con 200 000 lineas usa varios GB y baja a menos de 4 fps. Para Forja
  habria que escribir un editor virtualizado propio (rope, lineas visibles, cursor,
  seleccion, IME, deshacer): es el componente mas dificil de la aplicacion.
- El editor de `gpui-kit` solo maqueta lo visible: la memoria apenas crece con el
  archivo (de 83 a 123 MB) y la fluidez no cambia.
- En reposo GPUI usa menos de la mitad de memoria que la mejor variante de egui.
- El precio de GPUI esta en el desarrollo: compila unas 3 veces mas lento, el
  binario es mayor y arrastra el doble de dependencias.

## Lo que no se pudo medir (y queda para revision manual)

- Escritura real por teclado: `ñ` con tecla muerta, acentos, IME, copiar y pegar,
  deshacer y seleccion con el raton. Los datos de arriba prueban insercion programada
  y scroll, no la experiencia de teclear. Lista de comprobacion en `spikes/REPORTE.md`.
- macOS y Linux: solo se midio Windows.
- Memoria de GPU dedicada: no aparece en la memoria del proceso.
- Coste de mantenimiento a largo plazo: un spike no lo mide.

## Decision propuesta

Usar **GPUI con `gpui-kit`** en `forja-ui`.

Motivos: cumple el requisito de poca RAM con margen, y el editor de codigo, el
componente mas critico y caro de escribir, ya existe y escala a archivos grandes. Con
egui habria que construirlo desde cero para alcanzar lo mismo.

## Consecuencias

- **Licencias:** GPUI, `gpui-base`, `gpui-component` y `gpui-kit` son Apache-2.0,
  compatibles con un proyecto MIT. Al distribuir binarios hay que incluir sus avisos de
  licencia. No se usa ningun crate GPL de Zed (`editor`, `workspace`...).
- **Versiones:** GPUI es 0.x y `gpui-kit` 1.0.0 salio el 2026-12-14 fijando
  `gpui = "=0.3.0"`. Se fijan versiones exactas y se actualiza a mano, en un issue
  propio.
- **Aislamiento:** solo `forja-ui` depende de GPUI. `forja-core` sigue sin UI, asi que
  cambiar de framework mas adelante solo afecta a esa crate.
- **CI:** la compilacion sera mas lenta. Convendra cachear `target` (ya se usa
  `rust-cache`) y, si hace falta, compilar `forja-ui` solo en Linux en el job de lint.
- **Riesgo:** dependemos de dos proyectos externos jovenes (GPUI fuera de Zed y la
  capa de Longbridge). Si `gpui-kit` se abandona, el plan B es GPUI con un editor propio
  basado en `gpui-base`, o volver a evaluar egui con editor propio.

## Alternativas descartadas

- **egui con `TextEdit`:** inviable para archivos grandes (datos arriba).
- **egui con editor propio:** posible y con binario y compilacion menores, pero es
  escribir el componente mas dificil del producto antes de tener producto.
