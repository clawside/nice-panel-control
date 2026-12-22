#!/usr/bin/env bash
# Arranca el prototipo del panel en modo desarrollo (Fedora/Linux).
# Uso: ./scripts/dev-panel.sh
set -euo pipefail

cd "$(dirname "$0")/../apps/panel"

if ! command -v npm >/dev/null 2>&1; then
  echo "Falta npm en el PATH (instala Node 22 LTS)." >&2
  exit 1
fi

if [ ! -d node_modules ]; then
  npm install
fi

npm run tauri dev
