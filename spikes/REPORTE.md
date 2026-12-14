# Reporte del spike de UI (issue #10) para retomar

Fecha: 2026-12-14. Estado: **mediciones hechas, ADR en propuesta, pendiente tu aprobacion.**

## Resumen en tres lineas

1. GPUI con `gpui-kit` usa 76 MB en reposo y 123 MB con un archivo de 200 000 lineas,
   y mantiene ~143 fps. egui usa 126 a 200 MB en reposo y entre 2 y 4 GB con ese
   archivo, a 3,6 fps.
2. La causa es el editor: el `TextEdit` de egui maqueta todo el texto; el editor de
   `gpui-kit` solo lo visible.
3. GPUI cuesta mas al desarrollar: compila unas 3 veces mas lento (7,4 min en frio),
   pesa 23 MB y arrastra 802 crates.

Recomendacion: GPUI + `gpui-kit`. Datos y razones en `docs/adr/0001-framework-ui.md`.

## Que falta (en orden)

1. **Tu prueba manual de escritura** (no la pude hacer: requiere teclear en la ventana).
   Lista de comprobacion abajo. Si algo falla en GPUI, cambia la recomendacion.
2. **Aprobar o ajustar el ADR.** Al aprobarlo: estado "aceptada", actualizar la seccion
   "Pendiente" de `CLAUDE.md` y cerrar el issue #10.
3. Despues, el issue #11 (arbol de archivos) ya sobre el framework elegido.

## Como repetirlo

Desde PowerShell, en la raiz del repo:

```powershell
cd spikes\gpui; cargo build --release; cd ..\..
```

```powershell
cd spikes\egui; cargo build --release --no-default-features --features glow; cd ..\..
```

Abrir un prototipo a mano (carpeta y archivo opcional):

```powershell
.\spikes\gpui\target\release\spike-gpui.exe D:\Github\Work\forja D:\Github\Work\forja\Cargo.toml
```

Medir (en reposo 5 s, o con `-Bench` para scroll y escritura automaticos):

```powershell
.\spikes\measure.ps1 -Exe .\spikes\gpui\target\release\spike-gpui.exe -Dir D:\Github\Work\forja -File D:\Github\Work\forja\Cargo.toml -Seconds 15 -Bench
```

Los archivos de 10 000 y 200 000 lineas se generaron en una carpeta temporal; para
recrearlos basta repetir una linea de Rust con `ñ` y acentos N veces.

## Lista de comprobacion manual (hacer en los dos prototipos)

- [ ] Escribir `ñ`, `á`, `é` y `ü` con el teclado espanol (teclas muertas).
- [ ] Seleccionar con el raton y con Shift + flechas; copiar, cortar y pegar con Ctrl+C/X/V.
- [ ] Deshacer y rehacer (Ctrl+Z / Ctrl+Y).
- [ ] Abrir un archivo grande desde el arbol y moverse con Ctrl+Fin y Re Pag.
- [ ] Notar si al teclear hay retraso visible.
- [ ] Revisar que el texto se vea nitido con tu escala de pantalla.

## Notas tecnicas

- egui 0.38 cambio su API (`App::ui`, `egui::Panel`); el prototipo ya esta adaptado.
- Con egui, quitar `wgpu` y las fuentes del sistema baja la memoria en reposo de
  200 a 126 MB y el binario de 13 a 6,6 MB.
- `gpui-kit` 1.0.0 se publico el mismo dia del spike y fija `gpui = "=0.3.0"`.
- `measure.ps1` a veces registra la ultima muestra por encima del pico cuando el
  proceso se cierra; por eso el ADR da rangos para el archivo grande de egui.
- Los spikes estan fuera del workspace (`exclude = ["spikes"]`): no afectan a la CI.
