# Build de Windows 10 x64 (fase 1)

Verificado el 2026-12-22 en la PC de desarrollo (Fedora): el workspace Rust
resuelve su `target_directory` en la raíz del repo, y el workflow apunta a las
rutas correctas dentro de ese target del workspace.

## Salida real de `cargo metadata --format-version 1 --no-deps`

```json
{
  "target_directory": "/home/clawside/proyectos/cyber-control/target",
  "workspace_root": "/home/clawside/proyectos/cyber-control",
  "packages": [
    "ciber-tarifa",
    "ciber-servidor",
    "ciber-agente",
    "ciber-protocolo",
    "nice-panel-control"
  ]
}
```

En Windows el `target_directory` será `<repo>\target`, así que los artefactos
quedan en:

```
apps\panel\src-tauri\target\x86_64-pc-windows-msvc\release\bundle\nsis\Nice Panel Control_0.1.0_x64-setup.exe
apps\panel\src-tauri\target\x86_64-pc-windows-msvc\release\nice-panel-control.exe
```

(Con el workspace, `tauri build --target x86_64-pc-windows-msvc` deja el
binario y el bundle bajo el `target/` de la raíz del workspace:
`<repo>\target\x86_64-pc-windows-msvc\release\`. El workflow
`.github/workflows/windows.yml` usa esas dos rutas ordenadas por
`cargo metadata` y `if-no-files-found: error` para que la publicación del
artefacto falle si falta alguno.)

## Comandos en la PC Windows

Requisitos: Rust stable MSVC (`rustup`), Node 22 LTS, y Visual Studio Build
Tools con el workload **"Desktop development with C++"** (el linker MSVC).
No hace falta internet después de instalar: WebView2 va como
`offlineInstaller` embebido.

```powershell
cargo test -p ciber-tarifa
cd apps/panel
npm ci
npm run build
npx tauri build --target x86_64-pc-windows-msvc --bundles nsis
```

## CI en GitHub Actions

- Workflow: `.github/workflows/windows.yml` (`workflow_dispatch` + push a
  `main` en cambios de `crates/tarifa`, `apps/panel`, `Cargo.toml` o el propio
  workflow).
- Artefacto: **`nice-panel-control-windows`** con el instalador NSIS y
  `nice-panel-control.exe`.
- Estado al 2026-12-22: GitHub Actions está desactivado por GitHub para la
  cuenta/repositorio ("GitHub Actions is currently disabled for this
  repository"); hay que pedir soporte a GitHub o compilar localmente. El
  workflow en sí quedó `state: active` cuando Actions se reactive.
- **Windows 10 no está probado**: falta instalar el `.exe` en un equipo real.
