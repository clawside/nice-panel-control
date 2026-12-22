#!/usr/bin/env bash
# Prueba visual del panel en Linux con Vite + Tauri en modo dev.
# Uso: ./scripts/ver-panel.sh   (muestra la herramienta y libera el puerto 1420)
set -euo pipefail

cd "$(dirname "$0")/../apps/panel"

# Si quedó un Vite colgado de una corrida anterior, lo cerramos.
pkill -f "node_modules/.bin/vite" 2>/dev/null || true
sleep 0.5

exec ./node_modules/.bin/tauri dev --no-watch
