#!/usr/bin/env bash
# Prueba de humo del servidor en localhost (modo dev-insecure).
# Uso: ./scripts/smoke-servidor.sh
set -euo pipefail
cd "$(dirname "$0")/.."

rm -f /tmp/np-test.db*
NICEPANEL_ADMIN_PASSWORD="clave-fuerte-1" ./target/debug/ciber-servidor \
  --db /tmp/np-test.db --listen 127.0.0.1:8899 --dev-insecure > /tmp/np-srv.log 2>&1 &
SRV=$!
trap 'kill $SRV 2>/dev/null || true' EXIT
sleep 1.5

echo "-- salud --"
curl -sS http://127.0.0.1:8899/api/v1/salud; echo
TOKEN=$(curl -sS -X POST http://127.0.0.1:8899/api/v1/auth/login \
  -H 'content-type: application/json' \
  -d '{"usuario":"admin","password":"clave-fuerte-1"}' | python3 -c "import sys,json; print(json.load(sys.stdin)['token'])")
echo "token len: ${#TOKEN}"
echo "-- estado --"
curl -sS http://127.0.0.1:8899/api/v1/estado -H "authorization: Bearer $TOKEN" \
  | python3 -c "import sys,json; d=json.load(sys.stdin); print('pcs:', [(p['id'],p['estado']) for p in d['pcs']], 'tarifa:', d['tarifa_vigente']['precio_bloque_ves'])"
echo "-- iniciar --"
SID=$(curl -sS -X POST http://127.0.0.1:8899/api/v1/sesiones/iniciar \
  -H "authorization: Bearer $TOKEN" -H 'content-type: application/json' \
  -d '{"pc_id":"PC-01","idempotency_key":"cli-1"}' | python3 -c "import sys,json; print(json.load(sys.stdin)['sesion']['id'])")
echo "sesion: $SID"
echo "-- finalizar --"
curl -sS -X POST http://127.0.0.1:8899/api/v1/sesiones/finalizar \
  -H "authorization: Bearer $TOKEN" -H 'content-type: application/json' \
  -d "{\"sesion_id\":\"$SID\",\"idempotency_key\":\"cli-fin-1\"}"; echo
echo "SMOKE_OK"
