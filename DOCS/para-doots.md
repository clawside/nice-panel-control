# Nice Panel Control — estado del proyecto (fase 1)

> Para Doots. Proyecto anteriormente llamado **Cyber Control**; ahora es una
> aplicación de **Nice Photo Store**. Solo cambió la identidad visual: mismas
> funciones, misma tarifa, misma arquitectura. Sigue siendo **fase 1
> (prototipo con datos simulados)**.

## Resumen

Panel de control para un cibercafé con 4 PC de clientes en Windows 10 (4 GB de
RAM), 2 PC administrativas en la misma LAN y un servidor central en Rust con
SQLite que debe funcionar sin internet. El panel es una app de escritorio
**Tauri 2 + TypeScript**; los agentes de las PC clientes serán binarios Rust
ligeros sin WebView.

Ahora mismo (fase 1) hay un **prototipo visual ejecutable del panel** con
datos simulados. Todavía **no** hay servidor LAN, ni SQLite, ni agentes, ni
conexión real.

## Lo que cambió con la nueva marca

| Elemento | Antes | Ahora |
|---|---|---|
| Nombre visible / ventana / `<title>` | Cyber Control | **Nice Panel Control** (subtítulo Nice Photo Store) |
| Barra lateral | Azul marino oscuro | **Blanca**, con filete naranja→azul y acento naranja en la sección activa |
| Identifier | `store.inversionesjorrod.cybercontrol` | `store.nicephotostore.nicepanelcontrol` |
| Paquete Rust/panel | cyber-control-panel | nice-panel-control |
| Icono | monitor azul | esfera blanca con bandas naranja y azul (provisional) |
| Pantalla de carga | no existía | splash ligero con logo, nombre y estados reales |

Sin tocar: tarifa (`crates/tarifa`), historial, configuración, sesiones,
cálculo de bloques, el texto "A cobrar en Saint" ni los nombres de equipo
"CybeRetail W10" (son datos, no marca).

## Identidad visual

- Paleta: **blanco, naranja y azul**; se conservan los colores semánticos
  (verde disponible, rojo Finalizar, ámbar demo).
- **Marca provisional**: `apps/panel/src/assets/marca-provisional.svg`
  (esfera blanca + bandas naranja `#f97316` y azul `#1d4ed8`). Se accede por
  `apps/panel/src/lib/marca.ts`. El propio SVG y el splash dicen *"Marca
  provisional · se sustituirá por el logo oficial"*. **No es el logo oficial.**
  Sustituir ese archivo por el logo oficial no requiere tocar código.
- Interfaz en español, estilo SaaS limpio: fondo gris frío, tarjetas blancas,
  azul como acento de acción, bordes sutiles. Cuadrícula 2×2 de PC-01 a PC-04,
  temporizador grande, monto estimado en Bs., estado visible sin depender solo
  del color (punto + texto + borde + icono).
- Diseño verificado a 1366×768 y ~1920×1080 (sin scroll a 1366×768).

## Pantalla de carga (splash)

- Archivos: `apps/panel/src/splash.ts` y `src/estilos/splash.css`.
- **Video local opcional de 4 segundos**, silenciado y sin internet
  (`apps/panel/src/assets/intro-marca-4s.mp4`, 85 KB, H.264 sin audio,
  recortado a 4 s para no repetir el logo inmóvil). Si el video falla o el
  códec no está, queda el **SVG animado con CSS** como respaldo.
- Estados honestos de la fase 1 (no hay servidor): **Iniciando aplicación →
  Preparando panel (modo demo, sin servidor) → Listo · modo demo**, con barra
  y porcentaje. No dice "Conectando al servidor" para no simular una conexión.
- **No bloquea el arranque**: la app se pinta debajo de inmediato y el splash
  desaparece cuando termina la carga real (consulta de tarifa a Rust); si el
  video sigue, se corta.
- Si la carga falla: tarjeta de error roja con el detalle y botones
  *Reintentar* / *Continuar en modo local*.
- `NICE_PANEL_QA_SPLASH_MS=<ms>` es solo para pruebas (0 por defecto); no
  afecta el uso normal.

## Tarifa (sin cambios)

- 250 VES por bloque de 15 minutos, con 5 minutos de tolerancia.
- Regla real: **el bloque N cubre hasta N·15 + 5 minutos** → 20, 35, 50, 65…
  Ejemplos: 15, 16, 20 → 250 | 21, 26, 30, 35 → 500 | 36, 50 → 750 |
  60, 65 → 1.000.
- Sesión iniciada: mínimo 250 VES. Sin sesión: 0 VES.
- Importes **enteros** (`u32`), nunca floats. Tarifa, tolerancia y mínimo
  configurables.
- Fuente única: `crates/tarifa` (Rust puro, solo `serde`). El panel la consume
  vía el comando Rust `tarifa_demo`; si se abre en navegador usa un espejo TS
  idéntico que desaparece en la fase 2.

## Arquitectura (sin cambios)

```
cyber-control/
├── Cargo.toml                 workspace Rust
├── crates/
│   ├── tarifa/                ciber-tarifa — cálculo de tarifa (puro, con tests)
│   ├── servidor/              esqueleto vacío (fase 2: SQLite + API LAN)
│   ├── agente/                esqueleto vacío (fase 3: agente Windows ligero)
│   └── protocolo/             esqueleto vacío (fase 2: contrato compartido)
├── apps/panel/                Panel Tauri 2 + TypeScript (Vite)
│   ├── src/                   main.ts, splash.ts, estilos/, lib/, vistas/, assets/
│   └── src-tauri/             núcleo Rust del panel (comandos tarifa_demo,
│                              tarifa_actual, formato_bs, qa_splash_ms)
├── DOCS/                      capturas, informe de marca, pruebas manuales
└── .github/workflows/windows.yml   CI Windows (NSIS + WebView2 offlineInstaller)
```

Decisiones de diseño para la fase 2 (ya previstas, aún no implementadas):

- El servidor será un binario **sin ventana** que corre en la PC
  administrativa principal; debe poder iniciarse sin abrir el panel.
- La segunda PC administrativa solo abre el panel y apunta a la IP de la
  principal. Sin bases duplicadas ni replicación.
- El servidor será la fuente de verdad: persistir sesiones en SQLite,
  sobrevivir reinicios, manejar desconexiones y evitar finalizar dos veces la
  misma sesión.
- Los 4 agentes se conectan al mismo servidor. No hay séptima PC ni servidor
  físico dedicado.
- No hay pagos, facturación, caja ni integración con Saint: solo se muestra el
  consumo y el monto a cobrar allí.

## Verificación hecha (Linux/Fedora, equipo de desarrollo)

- `cargo test -p ciber-tarifa`: **18 pruebas en verde** (ejemplos 250/500/750/
  1000, límites 20/21, 35/36, 50/51, 65/66, sin sesión = 0, mínimo 250,
  tarifa/tolerancia/mínimo configurables, saturación, formato, JSON entero).
- `npm run build` (tsc + vite): OK; binario release de Tauri 2 compila y se
  ejecuta en el escritorio.
- Prueba funcional headless (Chromium sobre `dist/`): marca, título,
  navegación Panel/Historial/Configuración, iniciar, finalizar con modal
  (cancelar mantiene la sesión; confirmar finaliza y guarda en historial),
  historial, tarifa configurable y reinicio → todo OK.
- Bug encontrado y corregido en esta vuelta: el modal de confirmación no
  aparecía (`confirmando` vivía en la vista y el re-render no ocurría). Se
  movió al estado global y se añadió a la huella de re-render.

## Windows 10 — pendiente y no verificado

- El código es multiplataforma. El workflow `.github/workflows/windows.yml`
  compila en `windows-latest` con `npx tauri build --target
  x86_64-pc-windows-msvc --bundles nsis` con WebView2 `offlineInstaller`
  embebido, para que funcione sin internet
  una vez instalado.
- **No se compiló ni ejecutó nada en Windows en esta sesión** (solo
  Linux/Fedora). No está comprobado que la marca se vea correctamente en
  Windows 10 ni que el instalador NSIS haya corrido.
- Para cerrarlo: correr el workflow (o el build en una máquina Windows),
  instalar el `.exe`, abrir la app y ver el splash y la ventana titulada
  "Nice Panel Control".

## Capturas

- `DOCS/captura-splash.png` — splash en estado "Listo 100 %" (capturado con
  retardo de QA; en uso normal dura < 1 s).
- `DOCS/captura-1366x768.png` — panel a 1366×768.
- `DOCS/captura-1920x1080.png` — panel a ~1920×1080.
- `DOCS/informe-marca.md` — informe completo del cambio de marca.

## Siguiente paso sugerido

Revisar y aprobar el diseño de la fase 1 (aún no se ha aprobado el diseño).
Después, fase 2: servidor LAN + SQLite y conectar el panel a él; luego los
agentes Windows. Nada de eso está implementado todavía.
