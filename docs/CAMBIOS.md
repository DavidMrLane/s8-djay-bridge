# S8 Bridge: cambios hechos sobre la versión original

Este documento compara [s8-djay-bridge v0.2.0](https://github.com/DavidMrLane/s8-djay-bridge) (commit `4d4c2f2`) con estos cambios encima. Primero los hice y usé a diario en una versión anterior con el **Traktor Kontrol S8** y **djay Pro 6.0.3** en una Mac Mini, y después los pasé a la estructura de v0.2.0. Las funciones solo para el S8 (Looper, luz de FX Select) quedan apagadas en el S5 y el D2.

Las capturas de las pantallas **no son montajes**. Salen del mismo código de dibujo del bridge (`skia_screen`), compilado dos veces: una con v0.2.0 y otra con estos cambios. Las dos versiones reciben exactamente los mismos datos de prueba (canciones, waveform, cues y tempo).

---

## Resumen

| Área | Antes | Después |
|---|---|---|
| Pantalla del deck | Datos en texto plano, cursor de reproducción en el centro | Tono y BPM en etiquetas de color, tiempo restante en rojo en los últimos 30 s, parte ya tocada más oscura, cursor más a la izquierda, nombres de cues |
| Decks C/D | Sin waveform ni datos | Waveform (la canción completa desde el archivo de audio cuando djay no la manda), loop, beat grid, cues, nombre y carátula |
| Navegador | Navegación de v0.2.0 | La misma navegación, más carpetas azules, tocar Browse para abrir, y volver a pedir la lista cuando "Opening list…" tarda |
| Looper | No existía | Modo Looper en los pads con pantallas, 3 páginas, colores de djay, imagen del pack y faders con soft takeover |
| Packs de Looper | Solo los de djay | Selector de packs (con imágenes) en la perilla Browse y app **Looper Pack Maker**: loops propios **con sus nombres en djay** |
| Overlays | Solo BPM y tono | También el loop al tocar la perilla, aunque no haya telemetría |
| LEDs | FX Select apagado | FX Select tenue en reposo y a tope al presionar |

---

## 1. Pantalla de los decks

![Pantallas de los decks: antes y después](img/pantalla_decks.png)

El botón de abajo a la derecha de cualquiera de las dos pantallas cambia ambas entre el waveform original de v0.3.0 (cursor al centro, colores de las secciones de djay) y el alternativo. Arranca con el original y recuerda el último que usaste. Con `--alternate-waveform` en el comando de arranque empieza con el alternativo. Los dos conservan los colores de las secciones de djay. Los puntos 3 a 5 y el parpadeo de la waveform completa son del alternativo.

1. **Tono y BPM en etiquetas.** El tono toma el color de la rueda Camelot y el BPM va en una etiqueta gris. Los datos se separaron del borde derecho.
2. **Últimos 30 segundos.** El tiempo pasa a cuenta regresiva en rojo y parpadea, como en djay. La waveform completa de arriba también parpadea en rojo.
3. **Cursor de reproducción 20 % a la izquierda.** Así se ve más de lo que viene que de lo que ya pasó. La waveform, el grid, los loops y los cues siguen la misma posición.
4. **Nombres de los cues** (Intro, Build, Drop…) sobre la waveform de detalle.
5. **La parte ya tocada se oscurece** en la waveform completa.

![Detalle de los datos del deck](img/zoom_datos.png)

### Decks C y D

La telemetría SYSTEM ONE de djay solo cubre los decks A y B. Para los decks C y D, el bridge ahora lee el canal **PERFORMER LCD** y saca de él:

- la waveform completa y la de detalle. djay muchas veces manda a C/D una waveform completa vacía o a medias; entonces el bridge usa el análisis de djay si lo puede leer, o **decodifica el archivo de audio de la canción** y dibuja la waveform completa en cuanto se carga (`file_waveform.rs`, menos de un segundo por canción). Las canciones de streaming (Apple Music, Spotify) no se pueden leer y se siguen dibujando mientras suenan;
- el loop activo;
- los hot cues con sus colores;
- el beat grid, desde los análisis de djay (`beatgrid.rs`). djay 6 ahora guarda los análisis nuevos en otro formato binario que no se puede leer (`DJMD`), así que esto funciona con canciones analizadas antes de ese cambio;
- el título y el artista, desde el historial de djay (`deck_history.rs`), porque ese canal no los envía;
- la carátula de los tracks cargados desde djay, leída de la imagen que trae el archivo de audio (ID3 de MP3/AIFF/WAV, M4A, FLAC) cuando ya se sabe el título (`cover_art.rs`).

![Deck C con la waveform completa sacada del archivo de audio](img/deck_cd_overview.png)

**Colores de las secciones.** Los decks C/D toman los colores de las secciones de la waveform completa que djay manda por PERFORMER, tanto arriba como en el detalle. Si no llega, usan los colores de los hot cues, y solo después un color único del deck.

**Colores en el S8.** La waveform conserva el azul del rosado de djay (Chorus), que antes salía rojo, y los ámbar se mueven un poco hacia el naranja porque la pantalla del S8 los muestra más amarillos. Los pads de hot cue de los decks C/D toman los colores de los cues de djay en vez de una paleta fija, y el verde, el turquesa y el rojo rosado ya no caen en un color vecino en ningún deck.

**Cambia un ajuste de djay.** djay manda los colores del deck D al puerto `Rane PERFORMER LCD Right` solo si sus preferencias lo unen a su mapeo de PERFORMER LCD, y quita esa unión cuando el bridge se reconecta. Con PERFORMER activo, el bridge lo revisa cada 15 segundos y la repone con `defaults` si falta (`src/djay_lcd.rs`). Nunca reemplaza otra elección, y hace efecto la próxima vez que se abre djay.

---

## 2. Navegador de la biblioteca

![Navegador: antes y después](img/navegador_carpetas.png)

- **Carpeta azul** junto al nombre de la lista y en cada carpeta o playlist, para saber dónde estás en la biblioteca.
- **Tocar la perilla Browse** muestra la biblioteca, como en Traktor. Solo con `--browse-touch` en el comando de arranque; viene apagado. Se cierra sola 3 segundos después de soltarla, o 4 si la giraste o la presionaste. Al cargar una canción vuelve al deck, aunque sea la misma que ya tenía.
- **Listas largas.** El bridge salta junto a la fila y da un solo paso. Mientras djay va atrasado, una franja ámbar dice qué se espera.
- **Freeze** abre el Looper sin cambiar el modo de pads de la canción en djay.

La navegación es la de v0.2.0, con la selección directa de playlists y los saltos con Shift + Browse. Solo se añadió esto: si **"Opening list…"** espera más de 1.2 s, el bridge le pide la lista a djay otra vez cada 2 s, y acepta la respuesta aunque la lista nueva tenga el mismo título y la misma cantidad de filas que la anterior. Antes ese caso podía dejar la pantalla esperando.

---

## 3. Looper (nuevo)

**Freeze** cambia los pads al modo Looper. **Shift + Freeze** abre el Slicer.

![Pantalla del Looper](img/looper.png)

- Cada pantalla muestra 4 pistas. Cada pista tiene su barra de volumen y sus 6 loops, con los colores de djay.
- Arriba se ve la **imagen del pack** y su nombre; si lo llenaste con Looper Pack Maker, primero tu nombre y después el de djay ("Merengue Groove · EDM Vol. 1").
- **3 páginas**, dos filas de loops por página. Un **marco blanco** en cada columna marca los dos loops que controlan los pads.
- **Faders con soft takeover.** La marca blanca es la posición física del fader cuando todavía no alcanzó el volumen actual, así el volumen no salta.
- Los nombres de los loops son los mismos que muestra djay. Los pads libres dicen **"—"**.

![Selector de packs](img/looper_selector.png)

En modo Looper, la perilla **Browse** abre el selector de packs, con la imagen de cada uno. Al presionarla, el pack se carga en djay.

---

## 4. Overlays al tocar las perillas

![Overlays de loop y tono](img/overlays.png)

Tocar la perilla de **Loop** muestra el largo del loop, también en los decks C/D. Si todavía no hay telemetría, muestra "Loop —". Antes no aparecía nada.

---

## 5. Looper Pack Maker (app nueva)

![Looper Pack Maker](img/looper_pack_maker.png)

djay ignora las carpetas de packs nuevas, pero sí toca los archivos de audio que haya dentro de un pack que ya conoce. La app aprovecha eso: **reemplaza los loops de un pack existente** y guarda una copia del original.

```mermaid
flowchart LR
    A[Loops propios<br/>WAV / MP3 / FLAC] --> B[Ubicación automática<br/>por nombre de archivo]
    B --> C[Les cambias el nombre<br/>si quieres]
    C --> D[Se estiran al tempo del pack<br/>sin cambiar el tono]
    D --> E[FLAC 44.1 kHz 16 bit<br/>de 1 a 16 compases]
    E --> F[Respalda el pack<br/>y la biblioteca de djay]
    F --> G[Instala sobre el pack de djay<br/>y renombra los loops en djay]
    G --> H[djay y el S8<br/>muestran tus nombres]
```

- Cuadrícula de 8 pistas × 6 loops, con vista previa (barra espaciadora o doble clic). Al pasar el cursor por un loop aparece una X para quitarlo; al seleccionarlo le puedes **cambiar el nombre**.
- El BPM queda fijo al del pack destino. Los loops a otro tempo se **estiran** a ese tempo (WSOLA) sin cambiar el tono; el tempo se lee de la etiqueta BPM del archivo, de su nombre ("128bpm") o de su largo.
- **Tus nombres en djay.** djay saca el nombre de cada loop de su base de datos (`MediaLibrary.db`, una YapDatabase), no del `index.json` del pack. **Install in djay** cierra djay, respalda la base de datos, renombra los registros de los loops y vuelve a abrir djay (`djaydb.rs`). Los registros son bloques "TSAF" en los que el valor de bpm después de `contentPackUUID` tiene que empezar en una posición múltiplo de 4, así que se rehace el relleno de ceros para cada nombre nuevo; sin eso djay descarta el loop. **Restore** devuelve los nombres de djay.
- Los pads libres tocan un compás de silencio y dicen "—".
- Imagen propia para el pack, que se ve en djay y en el S8.
- Botones para escuchar el pack destino, restaurar el original, borrar packs propios y exportar o importar en ZIP.
- La lista de destino también muestra el resto del catálogo de Looper de djay (leído de la caché de djay), para saber cuáles bajar primero en djay.

---

## 6. LEDs

| Botón | Antes | Después |
|---|---|---|
| FX Select | Apagado | Tenue en reposo, a tope mientras se presiona |

---

## 7. Límites conocidos

- **Nombres de efectos:** djay no los envía por SYSTEM ONE ni por PERFORMER. También se probó la salida `beatFxDisplayIndex` del mapeo del DDJ-GRV6, y djay no la actualiza al cambiar de efecto.
- **Packs de Looper nuevos:** djay solo carga los packs de su catálogo. Por eso Looper Pack Maker reemplaza packs existentes en vez de crear packs nuevos.
- **Telemetría SYSTEM ONE:** cubre solo los decks A y B. Los decks C y D dependen del canal PERFORMER.
- **Avisos de djay:** djay no manda nada por SYSTEM ONE ni por PERFORMER cuando muestra un aviso (comprobado con el registro de macOS en el momento en que se abrió uno), así que no se pueden mostrar en el S8 desde MIDI.
- **Análisis de djay 6:** los análisis nuevos usan un formato binario que no se puede leer (`DJMD`), así que el beat grid de C/D solo sale de análisis viejos, y la waveform completa de C/D se saca del archivo de audio.
- **Nombre del pack en djay:** solo se renombran los loops; el registro del pack es más complejo y no se toca.
- **Al arrancar el bridge** djay puede descargar los decks o cambiar la salida de audio, como advierte el README de v0.2.0.

---

## 8. Archivos

| Archivo | Cambio |
|---|---|
| `src/bridge/looper.rs` | nuevo: pads del Looper, faders con soft takeover, selector de packs, luz de página en Freeze |
| `src/bridge/decks_cd.rs` | nuevo: título de los decks C/D (fila del PERFORMER, historial de djay) y beat grid |
| `src/skia_screen/looper.rs` | nuevo: pantallas del Looper y del selector, largo del loop del PERFORMER |
| `src/skia_screen/deck.rs`, `waveform.rs`, `drawing.rs` | rediseño del deck, cursor, nombres de cues, loop/grid/cues de C/D |
| `src/skia_screen/browser.rs` | carpetas azules |
| `src/skia_screen.rs` | estado del Looper, volver a pedir la lista, overlay del loop; el dibujo pasó a `render()` para poder probarlo sin hardware |
| `src/bridge/input.rs`, `incoming.rs`, `feedback.rs`, `browser.rs`, `state.rs`, `pads.rs` | conexiones de lo anterior, touch de Browse, luz de FX Select |
| `src/controller.rs` | `PadMode::Looper` (S8: Freeze; Shift + Freeze sigue siendo el Slicer) |
| `src/performer.rs` | decks C/D: loop, hot cues, beat grid, datos de la canción, filas del navegador, tiles de 1000 ms de djay 6 |
| `src/midi.rs`, `src/telemetry.rs` | feedback del Looper, nombres de cues |
| `src/beatgrid.rs`, `src/looper_pack.rs`, `src/deck_history.rs`, `src/cover_art.rs` | nuevos: grids y waveforms de los análisis de djay, packs del Looper con sus imágenes, historial, carátula embebida |
| `src/file_waveform.rs` | nuevo: waveform completa de C/D decodificada del archivo de audio (symphonia) |
| `profiles/Kontrol S8 Bridge.djayMidiMapping` | +56 controles y +56 salidas para el Looper de djay (canal MIDI 5); no se quitó nada |
| `tools/looper-pack-maker/` | app nueva; `src/djaydb.rs` renombra los loops en la biblioteca de djay |

Pasan las 105 pruebas del bridge y las 12 de Looper Pack Maker, incluidas las del relleno de los registros de djay comparadas con registros reales.

### Cómo se generaron las capturas

`ScreenState::draw` ahora llama a `render(&Canvas, first, count)`, así se puede dibujar un cuadro en una superficie de CPU sin controlador conectado. Una prueba local llenó el estado con los mismos datos en las dos versiones y guardó las dos pantallas (960 × 272).
