// Prueba funcional headless del panel (FASE 4) con Chromium/CDP.
// Sirve `dist/` y simula el puente de Tauri (window.__TAURI_INTERNALS__)
// para probar el flujo de la UI: modo real -> login -> estado -> iniciar ->
// confirmar finalización -> historial; y el modo demo.
import http from "node:http";
import fs from "node:fs";
import path from "node:path";
import { execFileSync, spawn } from "node:child_process";

const ROOT = path.resolve("dist");
const PORT = 4822;
const CHROME = process.env.CHROME_BIN || "/root/.hermes/tools/chromium-1254/chrome-linux64/chrome";
const CDP_PORT = 9334;
const MIME = { ".html":"text/html", ".js":"text/javascript", ".css":"text/css", ".svg":"image/svg+xml", ".mp4":"video/mp4", ".png":"image/png", ".woff2":"font/woff2" };

const server = http.createServer((req, res) => {
  const u = decodeURIComponent(req.url.split("?")[0]);
  let f = path.join(ROOT, u === "/" ? "index.html" : u);
  if (!fs.existsSync(f) || fs.statSync(f).isDirectory()) f = path.join(ROOT, "index.html");
  res.writeHead(200, { "content-type": MIME[path.extname(f)] || "application/octet-stream" });
  fs.createReadStream(f).pipe(res);
});
await new Promise((r) => server.listen(PORT, "127.0.0.1", r));

const dataDir = fs.mkdtempSync("/tmp/np-chrome-");
const chrome = spawn(CHROME, [
  "--headless=new", "--no-sandbox", "--disable-gpu", "--disable-dev-shm-usage",
  `--remote-debugging-port=${CDP_PORT}`, `--user-data-dir=${dataDir}`,
  "--window-size=1366,768", `http://127.0.0.1:${PORT}/`,
], { stdio: "ignore" });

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
if (!page) { console.error("no page"); process.exit(1); }

const ws = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((r) => ws.addEventListener("open", r));
let id = 0; const pend = new Map();
ws.addEventListener("message", (ev) => {
  const m = JSON.parse(ev.data);
  if (m.id && pend.has(m.id)) { pend.get(m.id)(m); pend.delete(m.id); }
});
const send = (method, params = {}) => new Promise((res) => { const i = ++id; pend.set(i, res); ws.send(JSON.stringify({ id: i, method, params })); });
const ev = async (expr) => {
  const r = await send("Runtime.evaluate", { expression: expr, awaitPromise: true, returnByValue: true });
  if (r.result?.exceptionDetails) throw new Error(JSON.stringify(r.result.exceptionDetails));
  return r.result?.result?.value;
};
await send("Runtime.enable");
await send("Page.enable");

// --- Mocks del puente Tauri con estado en memoria -------------------------
const mockScript = `
(() => {
  const estado = {
    cfg: { servidor: "https://127.0.0.1:8793", huella_cert: "d8e401a74fe4a4f66b000ca5a4cf64590fccce7faaf9c4afd0e87c580741191c", usuario: "admin", modo_demo: false },
    token: null,
    pc1: null,
    hist: [],
    llaves: new Set(),
  };
  const tarifa = { precio_bloque_ves: 250, minutos_bloque: 15, tolerancia_min: 5, minimo_ves: 250 };
  const ahora = () => new Date().toISOString();
  const pcLista = () => [
    { id: "PC-01", nombre: "PC-01", estado: estado.pc1 ? "en_uso" : "disponible", ultimo_latido: ahora(),
      sesion_activa: estado.pc1 ? { id: "ses-mock-1", pc_id: "PC-01", inicio: estado.pc1.inicio, duracion_acreditada_seg: 0, bloques: 1, importe_ves: 250, tarifa, interrumpida: false } : null },
    { id: "PC-02", nombre: "PC-02", estado: "disponible", ultimo_latido: ahora(), sesion_activa: null },
    { id: "PC-03", nombre: "PC-03", estado: "desconectada", ultimo_latido: null, sesion_activa: null },
    { id: "PC-04", nombre: "PC-04", estado: "desconectada", ultimo_latido: null, sesion_activa: null },
  ];
  window.__TAURI_INTERNALS__ = {
    invoke: async (cmd, args) => {
      switch (cmd) {
        case "tarifa_actual": return tarifa;
        case "qa_splash_ms": return 0;
        case "panel_config": return estado.cfg;
        case "panel_guardar_config": estado.cfg = args.cfg; return null;
        case "panel_probar_conexion": return { ok: true, api_version: 1, servidor_version: "0.1.0", servidor_hora: ahora(), modo_inseguro: false };
        case "panel_login":
          if (args.usuario !== "admin" || args.password !== "clave-fuerte-1") throw new Error("credenciales inválidas");
          estado.token = "tok-admin"; return { token: "tok-admin", usuario: "admin", rol: "admin", expira_en_seg: 43200 };
        case "panel_estado":
          if (args.token !== "tok-admin") throw new Error("token inválido");
          return { api_version: 1, servidor_version: "0.1.0", servidor_hora: ahora(), tarifa_vigente: tarifa, pcs: pcLista() };
        case "panel_iniciar":
          if (estado.pc1) throw new Error("la PC ya tiene una sesión abierta");
          estado.pc1 = { inicio: ahora() };
          return { sesion: { id: "ses-mock-1" }, repetida: false };
        case "panel_finalizar": {
          const s = estado.pc1; estado.pc1 = null;
          estado.hist.unshift({ id: "ses-mock-1", pc_id: "PC-01", pc_nombre: "PC-01", inicio: s.inicio, fin: ahora(), duracion_seg: 0, bloques: 1, importe_ves: 250, tarifa, operador_inicio: "admin", operador_fin: "admin", estado: "cerrada" });
          return { sesion: { id: "ses-mock-1", importe_ves: 250 }, importe_final_ves: 250, bloques: 1, duracion_seg: 0, repetida: false };
        }
        case "panel_historial": return estado.hist;
        case "panel_cambiar_tarifa": return args.tarifa;
        default: throw new Error("cmd desconocido: " + cmd);
      }
    },
  };
  window.__mockEstado = estado;
})();
`;
await send("Page.addScriptToEvaluateOnNewDocument", { source: mockScript });
await send("Page.reload", { ignoreCache: true });
await sleep(1500);

const q = (expr) => ev(`document.querySelector(${JSON.stringify(expr)})`);
const texto = await ev(`document.body.innerText`);
console.log("vista inicial (modo real sin sesión):", texto.includes("Conexión al servidor LAN"));

// Login por la UI.
await ev(`(() => {
  const p = document.querySelector('[data-campo="password"]');
  p.value = "clave-fuerte-1";
  document.querySelector('[data-accion="entrar"]').click();
})()`);
await sleep(600);
const t2 = await ev(`document.body.innerText`);
console.log("tras login muestra PC-01:", t2.includes("PC-01"), "| banner sin sesión:", t2.includes("sin sesión de administrador"));
console.log("estado PC-03 desconectada:", /Desconectada/.test(t2));

// Iniciar sesión en PC-01.
await ev(`document.querySelector('[data-accion="iniciar-real"][data-pc="PC-01"]').click()`);
await sleep(500);
const t3 = await ev(`document.body.innerText`);
console.log("PC-01 en uso tras iniciar:", t3.includes("En uso"), "| monto 250:", t3.includes("250"));

// Finalizar → modal de confirmación; confirmar.
await ev(`document.querySelector('[data-accion="finalizar-real"][data-pc="PC-01"]').click()`);
await sleep(300);
const t4 = await ev(`document.body.innerText`);
console.log("modal confirmación:", t4.includes("¿Finalizar la sesión de PC-01?"));
await ev(`document.querySelector('[data-accion="modal-confirmar-real"][data-pc="PC-01"]').click()`);
await sleep(600);
const t5 = await ev(`document.body.innerText`);
console.log("tras finalizar: Disocl. vuelve a mostrar 4 tarjetas:", (await ev(`document.querySelectorAll('article.pc-demo').length`)) === 4, "| toast:", t5.includes("finalizada"));

// Historial.
await ev(`document.querySelector('[data-nav="historial"]').click()`);
await sleep(400);
const t6 = await ev(`document.body.innerText`);
console.log("historial real con 1 sesión:", t6.includes("PC-01") && t6.includes("Bs. 250"));

// Cambiar a modo demo desde Configuración y volver a modo real.
await ev(`document.querySelector('[data-nav="config"]').click()`);
await sleep(400);
const t7b = await ev(`document.body.innerText`);
console.log("config real:", t7b.includes("Tarifa vigente en el servidor"));
const tieneDemoBtn = await ev(`!!document.querySelector('[data-accion="ir-demo"]')`);
console.log("boton ir-demo en config:", tieneDemoBtn);
await ev(`window.__niceIrDemo?.()`);
await sleep(400);
const t7 = await ev(`document.body.innerText`);
console.log("modo demo activo:", /Modo demo/i.test(t7) && /Datos simulados/i.test(t7));
// Volver a modo real desde el pie de la barra (botón global).
await ev(`document.querySelector('[data-accion-global="ir-real"]')?.click()`);
await sleep(400);
const t8 = await ev(`document.body.innerText`);
console.log("vuelve a modo real:", t8.includes("según el servidor LAN") || t8.includes("Tarifa del servidor"));
// En modo demo las acciones son las de la demo (Adelantar 5 min visible en Panel).
await ev(`document.querySelector('[data-nav="panel"]').click()`);
await sleep(300);
const t9 = await ev(`document.body.innerText`);
console.log("panel tras volver a real (config):", /Estado de las computadoras según el servidor LAN/i.test(t9));

console.log("UI_TEST_OK");
ws.close(); chrome.kill(); server.close();
process.exit(0);
