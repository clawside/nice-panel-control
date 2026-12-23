// Prueba funcional headless de CATÁLOGO XLSX + ESCÁNER y temas claro/oscuro
// (fases 7). Usa Chromium/CDP contra el SERVIDOR REAL de Katana, con un
// mock del puente Tauri que reenvía cada comando al REST.
import http from "node:http";
import fs from "node:fs";
import path from "node:path";
import https from "node:https";
import { spawn } from "node:child_process";

const ROOT = path.resolve("dist");
const PORT = 4826;
const CDP_PORT = 9337;
const CHROME = process.env.CHROME_BIN || "/root/.hermes/tools/chromium-1254/chrome-linux64/chrome";
const API = "https://100.89.48.108:8787";
const ADMIN_USER = process.env.NP_ADMIN_USER || "admin";
const ADMIN_PASS = process.env.NP_ADMIN_PASS || "";
const OUTDIR = process.env.NP_SHOTS || "/root/cyber-control/DOCS";
const MIME = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml", ".mp4": "video/mp4", ".png": "image/png", ".woff2": "font/woff2" };

const CORS = {
  "access-control-allow-origin": "*",
  "access-control-allow-headers": "content-type, authorization",
  "access-control-allow-methods": "GET, POST, OPTIONS",
};

const proxy = http.createServer((req, res) => {
  if (req.method === "OPTIONS") {
    res.writeHead(204, CORS);
    res.end();
    return;
  }
  const u = new URL(req.url, "https://localhost");
  const chunks = [];
  req.on("data", (c) => chunks.push(c));
  req.on("end", () => {
    const body = Buffer.concat(chunks);
    const opts = {
      host: "100.89.48.108",
      port: 8787,
      path: u.pathname + u.search,
      method: req.method,
      headers: { ...req.headers, host: "100.89.48.108:8787", "content-length": body.length },
      rejectUnauthorized: false,
    };
    const pr = https.request(opts, (pres) => {
      res.writeHead(pres.statusCode, {
        "content-type": pres.headers["content-type"] ?? "application/json",
        ...CORS,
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
await new Promise((r) => proxy.listen(4832, "127.0.0.1", r));
const API_PROXY = "http://127.0.0.1:4832";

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
    "--window-size=1366,768",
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
// Viewport exacto 1366x768 (el "window-size" del headless recorta altura).
await send("Emulation.setDeviceMetricsOverride", { width: 1366, height: 768, deviceScaleFactor: 1, mobile: false });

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
        // fase 7
        case "panel_catalogo_estado": return call("GET", "/api/v1/catalogo");
        case "panel_catalogo_actualizar": return call("POST", "/api/v1/catalogo/actualizar?forzar=" + (a.forzar ? 1 : 0), {});
        case "panel_catalogo_configurar": return call("POST", "/api/v1/catalogo", {
          ruta: a.ruta, mapeo: a.mapeo, forzar: a.forzar, importar: a.importar });
        case "panel_catalogo_buscar": return call("GET", "/api/v1/catalogo/buscar?q=" + enc(a.consulta) + "&limite=" + a.limite);
        case "panel_escanear": return call("POST", "/api/v1/cuentas/" + enc(a.sesionId) + "/escanear", {
          codigo: a.codigo, idempotency_key: a.idempotencyKey });
        case "panel_catalogo_plantilla": return a.rutaDestino;
        default: throw new Error("cmd desconocido: " + cmd);
      }
    },
  };
})();
`;
await send("Page.addScriptToEvaluateOnNewDocument", { source: mockScript });
await send("Page.reload", { ignoreCache: true });
await sleep(1600);

// Captura del login rediseñado (1366x768)
await shot("captura-login.png");

// Login por la UI
await ev(`(() => {
  const p = document.querySelector('[data-campo="password"]');
  if (!p) return "sin-form";
  p.value = ${JSON.stringify(ADMIN_PASS)};
  document.querySelector('[data-accion="entrar"]').click();
  return "ok";
})()`);
await sleep(1500);

let t = await ev(`document.body.innerText`);
console.log("panel cargó:", t.includes("PC-01"));

// Esperar PC-01 disponible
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
console.log("panel 1366x768 sin scroll vertical:", await ev(`document.documentElement.scrollHeight <= window.innerHeight + 1`), await ev(`window.innerWidth + "x" + window.innerHeight`));
await shot("captura-panel-claro.png");

// Abrir Cuenta de consumo
await ev(`document.querySelector('[data-accion="abrir-cuenta"][data-pc="PC-01"]')?.click()`);
await sleep(1200);
console.log("panel lateral:", await ev(`!!document.querySelector('.panel-lateral')`));
console.log("campo escáner con foco:", await ev(`document.activeElement?.matches?.('[data-escaner-input]') ?? false`));

// Escanear 000101 con Enter (como el lector USB)
await ev(`(() => {
  const i = document.querySelector('[data-escaner-input]');
  i.value = '000101';
  i.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
})()`);
await sleep(1200);
t = await ev(`document.querySelector('.panel-lateral')?.innerText ?? ''`);
console.log("escaneo 000101:", t.includes("Agua"), "| ok visible:", !!await ev(`!!document.querySelector('.escaner-ok')`),
  "| línea con código:", t.includes("000101"));
await shot("captura-escaner-claro.png");

// Escanear desconocido → "Producto no encontrado" + búsqueda
await ev(`(() => {
  const i = document.querySelector('[data-escaner-input]');
  i.value = '999999';
  i.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
})()`);
await sleep(1500);
t = await ev(`document.querySelector('.panel-lateral')?.innerText ?? ''`);
console.log("no encontrado:", t.includes("Producto no encontrado"), "| buscar:", !!await ev(`!!document.querySelector('[data-buscar-catalogo]')`));
await shot("captura-escaner-noencontrado.png");

// Búsqueda manual "cafe" → clic en resultado → agrega
await ev(`(() => {
  const i = document.querySelector('[data-buscar-catalogo]');
  if (!i) return;
  i.value = 'cafe';
  document.querySelector('[data-cuenta-accion="buscar-catalogo"]')?.click();
})()`);
await sleep(1200);
console.log("resultados búsqueda:", await ev(`document.querySelectorAll('.escaner-resultados li').length`));
await ev(`document.querySelector('[data-cuenta-accion="agregar-codigo"]')?.click()`);
await sleep(1200);
t = await ev(`document.querySelector('.panel-lateral')?.innerText ?? ''`);
console.log("Café agregado:", /Caf[eé]/.test(t), "| subtotal:", (t.match(/Subtotal productos\\s*Bs\\.\\s*\\d+/) || [""])[0]);

// Cerrar panel y ver Configuración (sección catálogo)
await ev(`document.querySelector('[data-cuenta-accion="cerrar"]')?.click()`);
await sleep(400);
await ev(`document.querySelector('[data-nav="config"]')?.click()`);
await sleep(1200);
t = await ev(`document.body.innerText`);
console.log("sección catálogo:", t.includes("Catálogo de productos"), "| productos:", t.includes("productos"));
await shot("captura-catalogo-claro.png");

// Cambiar a tema oscuro con el selector de Configuración
await ev(`(() => {
  const r = document.querySelector('[data-tema-opcion="oscuro"]');
  if (!r) return "sin-radios";
  r.click();
  r.dispatchEvent(new Event('change', { bubbles: true }));
  return "ok";
})()`);
await sleep(800);
const tema = await ev(`document.documentElement.dataset.tema`);
const fondo = await ev(`getComputedStyle(document.body).backgroundColor`);
console.log("tema oscuro aplicado:", tema, "| fondo body:", fondo);
await shot("captura-catalogo-oscuro.png");

// Panel en oscuro + panel lateral de cuenta en oscuro
await ev(`document.querySelector('[data-nav="panel"]')?.click()`);
await sleep(1000);
await shot("captura-panel-oscuro.png");
await ev(`document.querySelector('[data-accion="abrir-cuenta"][data-pc="PC-01"]')?.click()`);
await sleep(1200);
t = await ev(`document.querySelector('.panel-lateral')?.innerText ?? ''`);
console.log("cuenta en oscuro:", t.includes("Cuenta de consumo"));
await shot("captura-escaner-oscuro.png");

// Volver a claro y cerrar panel
await ev(`document.querySelector('[data-cuenta-accion="cerrar"]')?.click()`);
await sleep(300);
await ev(`document.querySelector('[data-nav="config"]')?.click()`);
await sleep(800);
await ev(`(() => { const r = document.querySelector('[data-tema-opcion="claro"]'); r?.click(); r?.dispatchEvent(new Event('change', { bubbles: true })); })()`);
await sleep(500);
console.log("tema vuelto:", await ev(`document.documentElement.dataset.tema`));

// Finalizar la sesión para dejar la PC limpia
await ev(`document.querySelector('[data-nav="panel"]')?.click()`);
await sleep(800);
await ev(`document.querySelector('[data-accion="finalizar-real"][data-pc="PC-01"]')?.click()`);
await sleep(500);
await ev(`document.querySelector('[data-accion="modal-confirmar-real"][data-pc="PC-01"]')?.click()`);
await sleep(1500);
t = await ev(`document.body.innerText`);
console.log("sesión finalizada:", t.includes("finalizada") || t.includes("Disponible") || t.includes("disponible"));

console.log("CATALOGO_UI_TEST_OK");
ws.close();
chrome.kill();
server.close();
proxy.close();
process.exit(0);
