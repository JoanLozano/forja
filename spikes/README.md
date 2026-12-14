# Spike de UI: egui frente a GPUI (issue #10)

Dos prototipos con el mismo alcance, fuera del workspace (no entran en la CI):

- Ventana con el arbol de archivos de una carpeta a la izquierda y un area de edicion a la derecha.
- Abrir un archivo con un clic; cursor, seleccion, scroll, deshacer, copiar y pegar.

Uso (cada uno en su carpeta):

```
cargo run --release -- <carpeta> [archivo]
```

Modo de medicion: con `SPIKE_BENCH=<segundos>` el prototipo abre el archivo, se desplaza
hacia abajo en cada fotograma, inserta un caracter cada 100 ms y se cierra al terminar.
Por `stderr` informa `first_frame_ms`, `frames` y el tiempo medio por fotograma.
`measure.ps1` lanza un prototipo y muestrea su memoria.

La decision y los datos estan en `docs/adr/0001-framework-ui.md`.
