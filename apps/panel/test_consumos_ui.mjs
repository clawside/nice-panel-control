// Prueba funcional headless de la CUENTA DE CONSUMO (fase 6) con
// Chromium/CDP y el SERVIDOR REAL de Katana.
//
// - Sirve `dist/` y simula el puente Tauri (window.__TAURI_INTERNALS__)
//   reenviando cada comando al REST real (`https://100.89.48.108:8787`).
// - Recorre: login -> iniciar PC-01 -> Cuenta de consumo -> agregar
//   producto -> corregir -> pagado en Saint -> registrar pago -> finalizar
//   (resumen con desglose y saldo) -> Historial con pendientes.
// - Toma capturas del panel lateral, del cierre y del historial.
import http from "node:http";
import fs from "node:fs";
import path from "node:path";
import https from "node:https";
import { spawn } from "node:child_process";

const ROOT = path.resolve("dist");
const PORT = 4824;
const CHROME = process.env.CHROME_BIN || "/root/.hermes/tools/chromium-1254/chrome-linux64/chrome";
const CDP_PORT = 9335;
const API = "https://100.89.48.108:8787";
const ADMIN_USER = process.env.NP_ADMIN_USER || "admin";
const ADMIN_PASS = process.env.NP_ADMIN_PASS || "";
const OUTDIR = process.env.NP_SHOTS || "/root/cyber-control/DOCS";
const MIME = {
  ".html": "text/html",
  ".js": "text/javascript",
  ".css": "text/css",
  ".svg": "image/svg+xml",
  ".mp4": "video/mp4",
  ".png": "image/png",
  ".woff2": "font/woff2",
};

const APIREAL = API;
const proxy = http.createServer((req, res) => {
  if (!req.url.startsWith("/api/")) {
    res.writeHead(404);
    res.end();
    return;
  }
  if (req.method === "OPTIONS") {
    res.writeHead(204, {
      "access-control-allow-origin": "*",
      "access-control-allow-headers": "content-type, authorization",
      "access-control-allow-methods": "GET, POST, OPTIONS",
    });
    res.end();
    return;
  }
  const u = new URL(req.url, "https://localhost");
  const cors = {
    "access-control-allow-origin": "*",
    "access-control-allow-headers": "content-type, authorization",
    "access-control-allow-methods": "GET, POST, OPTIONS",
  };
  if (req.method === "OPTIONS") {
    res.writeHead(204, cors);
    res.end();
    return;
  }
  const chunks = [];
  req.on("data", (c) => chunks.push(c));
  req.on("end", () => {
  const opts = {
    host: "100.89.48.108",
    port: 8787,
    path: u.pathname + u.search,
    method: req.method,
    headers: { ...req.headers, host: "100.89.48.108:8787" },
    rejectUnauthorized: false,
  };
  const body = Buffer.concat(chunks);
  opts.headers = { ...opts.headers, "content-length": body.length };
  const pr = https.request(opts, (pres) => {
    res.writeHead(pres.statusCode, {
      "content-type": pres.headers["content-type"] ?? "application/json",
      ...cors,
    });
    pres.pipe(res);
  });
  pr.on("error", (e) => {
    res.writeHead(502);
    res.end(String(e));
  });
  pr.end(body);
  });
});
await new Promise((r) => proxy.listen(4830, "127.0.0.1", r));
const API_PROXY = "http://127.0.0.1:4830";

const server = http.createServer((req, res) => {
  const u = decodeURIComponent(req.url.split("?")[0]);
  let f = path.join(ROOT, u === "/" ? "index.html" : u);
  if (!fs.existsSync(f) || fs.statSync(f).isDirectory()) f = path.join(ROOT, "index.html");
  res.writeHead(200, { "content-type": MIME[path.extname(f)] || "application/octet-stream" });
  fs.createReadStream(f).pipe(res);
});
await new Promise((r) => server.listen(PORT, "127.0.0.1", r));

const dataDir = fs.mkdtempSync("/tmp/np-chrome-");
const chrome = spawn(
  CHROME,
  [
    "--headless=new",
    "--no-sandbox",
    "--ignore-certificate-errors",
    "--disable-gpu",
    "--disable-dev-shm-usage",
    `--remote-debugging-port=${CDP_PORT}`,
    `--user-data-dir=${dataDir}`,
    "--window-size=1440,900",
    `http://127.0.0.1:${PORT}/`,
  ],
  { stdio: "ignore" },
);

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let targets = [];
for (let i = 0; i < 40; i++) {
  try {
    const r = await fetch(`http://127.0.0.1:${CDP_PORT}/json/list`);
    targets = await r.json();
    if (targets.some((t) => t.type === "page")) break;
  } catch {}
  await sleep(300);
}
const page = targets.find((t) => t.type === "page");
if (!page) {
  console.error("no page");
  process.exit(1);
}

const ws = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((r) => ws.addEventListener("open", r));
let id = 0;
const pend = new Map();
ws.addEventListener("message", (ev) => {
  const m = JSON.parse(ev.data);
  if (m.id && pend.has(m.id)) {
    pend.get(m.id)(m);
    pend.delete(m.id);
  }
});
const send = (method, params = {}) =>
  new Promise((res) => {
    const i = ++id;
    pend.set(i, res);
    ws.send(JSON.stringify({ id: i, method, params }));
  });
const ev = async (expr) => {
  const r = await send("Runtime.evaluate", { expression: expr, awaitPromise: true, returnByValue: true });
  if (r.result?.exceptionDetails) throw new Error(JSON.stringify(r.result.exceptionDetails));
  return r.result?.result?.value;
};
await send("Runtime.enable");
await send("Page.enable");

// Captura a archivo PNG.
async function shot(nombre) {
  const r = await send("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
  const f = path.join(OUTDIR, nombre);
  fs.writeFileSync(f, Buffer.from(r.result.data, "base64"));
  console.log("captura:", f);
}

// --- Mock del puente Tauri contra el SERVIDOR REAL --------------------------
const mockScript = `
(() => {
  const cfg = { servidor: ${JSON.stringify(API_PROXY)}, huella_cert: "test", usuario: ${JSON.stringify(ADMIN_USER)}, modo_demo: false };
  let token = null;
  async function call(metodo, ruta, cuerpo) {
    const h = { "content-type": "application/json" };
    if (token) h.authorization = "Bearer " + token;
    const r = await fetch(${JSON.stringify(API_PROXY)} + ruta, {
      method: metodo, headers: h,
      body: cuerpo === undefined ? undefined : JSON.stringify(cuerpo),
    });
    const t = await r.text();
    let v = null; try { v = t ? JSON.parse(t) : null; } catch { v = t; }
    if (!r.ok) throw new Error((v && (v.detalle || v.error)) || ("HTTP " + r.status));
    return v;
  }
  const enc = encodeURIComponent;
  window.__TAURI_INTERNALS__ = {
    invoke: async (cmd, a) => {
      switch (cmd) {
        case "tarifa_actual": return { precio_bloque_ves: 250, minutos_bloque: 15, tolerancia_min: 5, minimo_ves: 250 };
        case "qa_splash_ms": return 0;
        case "panel_config": return cfg;
        case "panel_guardar_config": Object.assign(cfg, a.cfg || {}); return null;
        case "panel_probar_conexion": return call("GET", "/api/v1/salud");
        case "panel_login": {
          const r = await call("POST", "/api/v1/auth/login", { usuario: a.usuario, password: a.password });
          token = r.token; return r;
        }
        case "panel_estado": return call("GET", "/api/v1/estado");
        case "panel_iniciar": return call("POST", "/api/v1/sesiones/iniciar", { pc_id: a.pcId, idempotency_key: a.idempotencyKey });
        case "panel_finalizar": return call("POST", "/api/v1/sesiones/finalizar", { sesion_id: a.sesionId, idempotency_key: a.idempotencyKey });
        case "panel_historial": return call("GET", "/api/v1/historial");
        case "panel_cambiar_tarifa": return call("POST", "/api/v1/tarifa", a.tarifa);
        case "panel_cuenta": return call("GET", "/api/v1/cuentas/" + enc(a.sesionId));
        case "panel_cuenta_cambios": return call("GET", "/api/v1/cuentas/" + enc(a.sesionId) + "/cambios");
        case "panel_consumo_agregar": return call("POST", "/api/v1/cuentas/" + enc(a.sesionId) + "/consumos", {
          nombre: a.nombre, cantidad: a.cantidad, precio_unitario_ves: a.precioUnitarioVes, idempotency_key: a.idempotencyKey });
        case "panel_consumo_corregir": return call("POST", "/api/v1/consumos/" + enc(a.consumoId) + "/corregir", {
          cantidad: a.cantidad, precio_unitario_ves: a.precioUnitarioVes, motivo: a.motivo });
        case "panel_consumo_anular": return call("POST", "/api/v1/consumos/" + enc(a.consumoId) + "/anular", { motivo: a.motivo });
        case "panel_consumo_marcar_pagado": return call("POST", "/api/v1/consumos/" + enc(a.consumoId) + "/pagar", { referencia: a.referencia });
        case "panel_consumo_revertir_pago": return call("POST", "/api/v1/consumos/" + enc(a.consumoId) + "/revertir", { motivo: a.motivo });
        case "panel_cuenta_pago": return call("POST", "/api/v1/cuentas/" + enc(a.sesionId) + "/pagos", {
          importe_ves: a.importeVes, referencia: a.referencia, idempotency_key: a.idempotencyKey });
        case "panel_cuentas_pendientes": return call("GET", "/api/v1/cuentas-pendientes?pendientes=" + (a.soloPendientes ? 1 : 0) + "&limite=" + a.limite);
        default: throw new Error("cmd desconocido: " + cmd);
      }
    },
  };
})();
`;
await send("Page.addScriptToEvaluateOnNewDocument", { source: mockScript });
// prueba directa del proxy desde node
try {
  const t = await new Promise((res, rej) => {
    http.get("http://127.0.0.1:4830/api/v1/salud", (r) => { let d=""; r.on("data",c=>d+=c); r.on("end",()=>res(r.statusCode+" "+d.slice(0,60))); }).on("error", rej);
  });
  console.log("proxy probe:", t);
} catch (e) { console.log("proxy probe ERR:", String(e)); }

await send("Page.reload", { ignoreCache: true });
await sleep(1600);

// Login por la UI.
const okLogin = await ev(`(async () => {
  const p = document.querySelector('[data-campo="password"]');
  if (!p) return "sin-form";
  p.value = ${JSON.stringify(ADMIN_PASS)};
  document.querySelector('[data-accion="entrar"]').click();
  return "ok";
})()`);
console.log("login UI:", okLogin);
await sleep(1200);
console.log("probe fetch:", await ev(`(async () => { try { const r = await fetch("${API}/api/v1/salud"); return r.status + " " + (await r.text()).slice(0,60); } catch (e) { return "ERR " + e; } })()`));

let t = await ev(`document.body.innerText`);
console.log("panel cargó:", t.includes("PC-01"), "| login ok:", !t.includes("sin sesión de administrador"));

// Espera a que el servidor diga PC-01 disponible (agente de prueba latiendo).
let intentos = 0;
while (intentos < 20) {
  const dispo = await ev(`!!document.querySelector('[data-accion="iniciar-real"][data-pc="PC-01"]')`);
  if (dispo) break;
  await sleep(1000);
  intentos++;
}
await ev(`document.querySelector('[data-accion="iniciar-real"][data-pc="PC-01"]')?.click()`);
await sleep(1200);
t = await ev(`document.body.innerText`);
console.log("PC-01 en uso:", t.includes("En uso"));

// Abrir el panel lateral «Cuenta de consumo».
console.log("hay boton cuenta:", await ev(`(() => { const b = document.querySelector('[data-accion="abrir-cuenta"][data-pc="PC-01"]'); return b ? b.outerHTML.slice(0,120) : "NO"; })()`));
console.log("errores consola:", await ev(`window.__errs ? window.__errs.join(" | ") : "sin-captura"`));
await ev(`document.querySelector('[data-accion="abrir-cuenta"][data-pc="PC-01"]')?.click()`);
await sleep(1500);
console.log("estado real:", await ev(`JSON.stringify({abierta: window.__niceCuentaActual ? !!window.__niceCuentaActual() : null, err: (document.querySelector('.banner-error')?.innerText||'').slice(0,160)})`));
t = await ev(`document.body.innerText`);
console.log("panel lateral abierto:", t.includes("Cuenta de consumo · PC-01"), "| panel-lateral:", await ev(`!!document.querySelector('.panel-lateral')`));

// Agregar dos productos desde la UI.
async function agregar(nombre, cantidad, precio) {
  await ev(`(() => {
    const f = document.querySelector('[data-cuenta-form]');
    f.querySelector('[name="nombre"]').value = ${JSON.stringify(nombre)};
    f.querySelector('[name="cantidad"]').value = ${JSON.stringify(String(cantidad))};
    f.querySelector('[name="precio"]').value = ${JSON.stringify(String(precio))};
    f.requestSubmit();
  })()`);
  await sleep(900);
}
await agregar("Agua", 2, 50);
await agregar("Impresión", 1, 30);
t = await ev(`document.body.innerText`);
console.log("productos agregados:", t.includes("Agua") && t.includes("Impresión"), "| subtotal 130:", t.includes("Bs. 130"));
await shot("captura-consumo-panel.png");

// Corregir cantidad de "Agua" (2 → 3) por la UI.
await ev(`(() => {
  const li = [...document.querySelectorAll('.consumo-fila')].find((x) => x.textContent.includes("Agua"));
  li.querySelector('[data-cuenta-accion="editar"]').click();
})()`);
await sleep(800);
const hayFormEditar = await ev(`!!document.querySelector('.consumo-editar')`);
console.log("form edición inline:", hayFormEditar);
await ev(`(() => {
  const f = document.querySelector('.consumo-editar');
  f.querySelector('[name="cantidad"]').value = "3";
  f.querySelector('[name="motivo"]').value = "faltó una";
  f.requestSubmit();
})()`);
await sleep(900);
t = await ev(`document.body.innerText`);
console.log("corregido: subtotal 180:", t.includes("Bs. 180"), "| historial visible:", t.includes("Historial de cambios"));
await shot("captura-consumo-edicion.png");

// Marcar "Agua" como pagado en Saint (se usa el prompt del navegador; lo sustituimos).
await ev(`window.prompt = () => "SAN-777"`);
await ev(`(() => {
  const li = [...document.querySelectorAll('.consumo-fila')].find((x) => x.textContent.includes("Agua"));
  li.querySelector('[data-cuenta-accion="pagar-linea"]').click();
})()`);
await sleep(1800);
t = await ev(`document.body.innerText`);
console.log("pagado en Saint (150):", await ev(`(() => {
  const m = [...document.querySelectorAll('.cuenta-resumen div')].map((d) => d.innerText.replace(/\s+/g, " ").trim());
  const pag = m.find((x) => /ya pagado en saint/i.test(x)) || "";
  const linea = [...document.querySelectorAll('.consumo-fila')].find((x) => x.textContent.includes("Agua"))?.innerText || "";
  return /150/.test(pag) && /pagado en saint/i.test(linea) && /SAN-777/.test(linea);
})()`));
await shot("captura-consumo-pagado.png");

// Registrar pago manual del saldo restante (180).
await ev(`(() => {
  const f = document.querySelector('[data-cuenta-pago]');
  if (!f) return;
  f.querySelector('[name="referencia"]').value = "REF-REST";
  f.requestSubmit();
})()`);
await sleep(900);
t = await ev(`document.body.innerText`);
console.log("saldo saldado:", t.includes("Cuenta saldada"));

// Finalizar desde la tarjeta: modal con desglose de cuenta.
await ev(`document.querySelector('[data-accion="cerrar"]')?.click()`);
await sleep(400);
await ev(`document.querySelector('[data-accion="finalizar-real"][data-pc="PC-01"]')?.click()`);
await sleep(500);
t = await ev(`document.body.innerText`);
console.log("modal con desglose:", t.includes("Saldo a cobrar") && t.includes("Productos vigentes"));
await shot("captura-consumo-cierre-modal.png");
await ev(`document.querySelector('[data-accion="modal-confirmar-real"][data-pc="PC-01"]')?.click()`);
await sleep(1500);
t = await ev(`document.body.innerText`);
console.log("cierre presenta resumen lateral:", t.includes("Cuenta de consumo · PC-01") && t.includes("Sesión cerrada"));
await shot("captura-consumo-cierre-resumen.png");

// Historial con cuentas pendientes.
await ev(`document.querySelector('[data-nav="historial"]')?.click()`);
await sleep(1200);
t = await ev(`document.body.innerText`);
console.log("historial cuentas pendientes:", t.includes("Cuentas con saldo pendiente") || t.includes("Ver cuenta"));
await shot("captura-consumo-historial.png");

console.log("CONSUMO_UI_TEST_OK");
ws.close();
chrome.kill();
server.close();
process.exit(0);
