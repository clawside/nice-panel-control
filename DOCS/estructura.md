# Estructura del workspace

```
cyber-control/
├── Cargo.toml                     # workspace Rust: tarifa (y más adelante servidor/agente)
├── crates/
│   ├── tarifa/                    # ciber-tarifa · cálculo de tarifa (SIN dependencias del SO)
│   ├── servidor/                  # (fase 2) fuente de verdad: SQLite + API LAN
│   ├── agente/                    # (fase 3) agente nativo de cada PC cliente (Windows)
│   └── protocolo/                 # (fase 2) tipos compartidos servidor ↔ panel ↔ agente
├── apps/
│   └── panel/                     # Panel administrativo Tauri 2 + TypeScript
│       ├── src/                   # frontend (Vite + TS, sin framework)
│       │   ├── main.ts            # shell: barra lateral, cabecera, ruteo de vistas
│       │   ├── estilos/           # CSS a mano (base + layout/componentes)
│       │   ├── lib/               # estado demo, tarifa (espejo TS), iconos, avisos, tipos
│       │   └── vistas/            # panel.ts, historial.ts, config.ts
│       └── src-tauri/             # núcleo Rust del panel (Tauri 2)
│           ├── src/lib.rs         # comandos: tarifa_demo, tarifa_actual, formato_bs
│           ├── src/main.rs
│           ├── tauri.conf.json    # ventana 1366×768, bundle NSIS (Windows), CSP
│           ├── capabilities/      # permisos Tauri (solo core:default)
│           └── icons/
├── scripts/                       # utilidades de build/empaquetado
└── .github/workflows/
    └── windows.yml                # CI Windows: MSI/NSIS + pruebas (fase 1: compila)
```

## Por qué esta división

- **`crates/tarifa` es una librería pura** (solo `serde`). El servidor será la
  fuente de verdad y el panel/agentes deben usar *la misma* fórmula. Un crate
  sin dependencias del sistema se prueba en cualquier SO y se puede mover a
  Windows/Linux sin cambios.
- **`apps/panel` es la única pieza con Tauri/WebView.** Mantener Tauri aislado
  del cálculo evita que un cambio de UI rompa la lógica de negocio.
- **`crates/servidor` y `crates/agente` van vacíos en la fase 1** (a propósito):
  la estructura deja el lugar, pero no se implementa nada hasta aprobar el
  diseño. El servidor será un binario **sin ventana** (bandeja/servicio de
  Windows) que corre en la PC administrativa principal; la segunda PC
  administrativa solo abre el panel y apunta a la IP de la principal.
- **`crates/protocolo`** existirá para que panel y agente hablen el mismo
  contrato (serde) sin duplicar tipos.

## Dependencias mínimas y justificación

| Dónde | Dependencia | Para qué | Por qué es mínima |
|---|---|---|---|
| `crates/tarifa` | `serde` (derive) | serializar `Tarifa`/`Consumo` al panel/agente | ya está en el ecosistema Tauri; sin runtime |
| `crates/tarifa` (dev) | `serde_json` | test de forma del JSON (enteros) | solo pruebas |
| `apps/panel/src-tauri` | `tauri` 2 | ventana + WebView + IPC | requisito del proyecto |
| `apps/panel/src-tauri` | `serde`, `serde_json` | argumentos/retorno de comandos | mínimos de Tauri |
| `apps/panel/src-tauri` | `ciber-tarifa` (path) | usar la fórmula real desde la UI | evita duplicar lógica |
| frontend | `@tauri-apps/api` | `invoke` de comandos | parte oficial de Tauri 2 |
| frontend (dev) | `vite`, `typescript` | build del frontend | mínimos para TS moderno |
| frontend (dev) | `@tauri-apps/cli` | `tauri dev` / `tauri build` | CLI oficial |

**No se usa** framework de UI (React/Vue/Svelte), librería de iconos, ni
fuentes de red: la UI es DOM + CSS a mano con SVG inline. Eso mantiene el
instalador pequeño y el arranque rápido en PCs de 4 GB de RAM.

## Fase 2 (aún NO implementada)

- `crates/servidor`: `rusqlite` (SQLite embebido, sin servidor de BD), un
  servidor HTTP/JSON local (`axum` o `tiny_http`) escuchando en la LAN, y
  persistencia de sesiones con idempotencia (evitar finalizar dos veces).
- `crates/agente`: binario Windows pequeño (sin WebView) que reporta latido y
  bloquea/desbloquea la estación.
- El panel deja de tener estado local: todo va al servidor; el indicador de
  conexión del encabezado se vuelve real.
