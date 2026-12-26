//! `nice-panel-puesto` — interfaz ligera de bloqueo del puesto (fase 9).
//!
//! Corre en la sesión interactiva del usuario estándar (p. ej. `Cyber`) como
//! tarea programada al iniciar sesión. No muestra consola.
//!
//! Responsabilidades:
//! - Aplica políticas HKCU del usuario estándar (bloqueo básico de gestión de
//!   tareas y atajos de teclado del shell) al arrancar.
//! - Se conecta al named pipe `\\.\pipe\NicePanelAgentPuesto` del servicio
//!   `NicePanelAgent`. Por cada línea `{"estado":"bloqueado"}` muestra la
//!   ventana de bloqueo (en su propio hilo con bucle de mensajes Win32);
//!   por `{"estado":"desbloqueado"}` la oculta; confirma con
//!   `{"ack":"bloqueado"|"desbloqueado"}` por el mismo pipe.
//! - Si el pipe se corta, conserva el último estado y reintenta cada 2 s; al
//!   reconectar el servicio reenvía el estado actual.
//! - Log best-effort en `%LOCALAPPDATA%\NicePanelPuesto\puesto.log`.

#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod win {
    use ciber_agente::bloqueo::{Bloqueo, MotivoPantalla, VistaPuesto};
    use ciber_agente::{EstadoPuesto, MensajeEstado, MotivoPuesto};
    use std::fs::OpenOptions;
    use std::io::{BufRead, BufReader, Write};
    use std::path::PathBuf;
    use std::time::Duration;

    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE,
        REG_DWORD,
    };

    /// Mismo nombre que `ciber_agente::servicio::NOMBRE_PIPE` (no se importa el
    /// módulo porque solo existe en compilación Windows del crate agente, que
    /// aquí también es Windows, pero se evita acoplar el tipo).
    const NOMBRE_PIPE: &str = r"\\.\pipe\NicePanelAgentPuesto";

    fn ruta_log() -> PathBuf {
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        base.join("NicePanelPuesto").join("puesto.log")
    }

    fn log(msg: &str) {
        let ruta = ruta_log();
        if let Some(dir) = ruta.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let ts = chrono_utc();
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&ruta) {
            let _ = writeln!(f, "{ts} {msg}");
        }
    }

    /// Timestamp UTC básico sin depender de chrono en este binario.
    fn chrono_utc() -> String {
        let segs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let dias = segs / 86400;
        let resto = segs % 86400;
        let (h, m, s) = (resto / 3600, (resto % 3600) / 60, resto % 60);
        // Cálculo civil desde 1970-01-01 (algoritmo de Howard Hinnant).
        let z = dias as i64 + 719_468;
        let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
        let mut y = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let mo = if mp < 10 { mp + 3 } else { mp - 9 };
        if mo <= 2 {
            y += 1;
        }
        format!("{y:04}-{mo:02}-{d:02}T{h:02}:{m:02}:{s:02}Z")
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn escribir_dword(ruta_subkey: &str, nombre_valor: &str, dato: u32) {
        let sub = wide(ruta_subkey);
        let nombre = wide(nombre_valor);
        let mut hkey: HKEY = std::ptr::null_mut();
        let rc = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                sub.as_ptr(),
                0,
                std::ptr::null(),
                0,
                KEY_SET_VALUE,
                std::ptr::null(),
                &mut hkey,
                std::ptr::null_mut(),
            )
        };
        if rc != ERROR_SUCCESS {
            log(&format!(
                "politica HKCU\\{ruta_subkey}: RegCreateKeyExW falló rc={rc}"
            ));
            return;
        }
        let bytes = dato.to_le_bytes();
        let rc2 = unsafe {
            RegSetValueExW(
                hkey,
                nombre.as_ptr(),
                0,
                REG_DWORD,
                bytes.as_ptr(),
                bytes.len() as u32,
            )
        };
        unsafe {
            RegCloseKey(hkey);
        }
        if rc2 != ERROR_SUCCESS {
            log(&format!(
                "politica HKCU\\{ruta_subkey}\\{nombre_valor}: RegSetValueExW falló rc={rc2}"
            ));
        }
    }

    /// Políticas HKCU para el usuario estándar (Task Manager y atajos del shell).
    fn aplicar_politicas() {
        let base_system = r"Software\Microsoft\Windows\CurrentVersion\Policies\System";
        let base_explorer = r"Software\Microsoft\Windows\CurrentVersion\Policies\Explorer";
        escribir_dword(base_system, "DisableTaskMgr", 1);
        escribir_dword(base_explorer, "NoWinKeys", 1);
        escribir_dword(base_explorer, "NoRun", 1);
        log("politicas HKCU aplicadas (DisableTaskMgr, NoWinKeys, NoRun)");
    }

    fn motivo_str(m: MotivoPantalla) -> &'static str {
        match m {
            MotivoPantalla::SinSesion => "sin_sesion",
            MotivoPantalla::Finalizada => "finalizada",
            MotivoPantalla::SinConexion => "sin_conexion",
        }
    }

    pub fn ejecutar() {
        log("nice-panel-puesto iniciando");
        aplicar_politicas();
        let bloqueo = Bloqueo::nuevo();
        let mut ultimo_estado: Option<EstadoPuesto> = None;

        loop {
            let archivo = match OpenOptions::new()
                .read(true)
                .write(true)
                .open(NOMBRE_PIPE)
            {
                Ok(f) => f,
                Err(e) => {
                    log(&format!("pipe no disponible ({e}); reintento en 2s"));
                    std::thread::sleep(Duration::from_secs(2));
                    continue;
                }
            };
            let mut escritor = match archivo.try_clone() {
                Ok(w) => w,
                Err(e) => {
                    log(&format!("try_clone pipe falló ({e}); reintento en 2s"));
                    std::thread::sleep(Duration::from_secs(2));
                    continue;
                }
            };
            log("conectado al pipe del servicio");
            let lector = BufReader::new(archivo);
            for linea in lector.lines() {
                let linea = match linea {
                    Ok(l) => l,
                    Err(e) => {
                        log(&format!("error leyendo pipe: {e}"));
                        break;
                    }
                };
                let texto = linea.trim();
                if texto.is_empty() {
                    continue;
                }
                let msg: MensajeEstado = match serde_json::from_str(texto) {
                    Ok(m) => m,
                    Err(_) => {
                        log(&format!("linea desconocida del servicio: {texto}"));
                        continue;
                    }
                };
                match msg.estado {
                    EstadoPuesto::Bloqueado => {
                        let motivo = match msg.motivo {
                            Some(MotivoPuesto::Finalizada) => MotivoPantalla::Finalizada,
                            Some(MotivoPuesto::SinConexion) => MotivoPantalla::SinConexion,
                            _ => MotivoPantalla::SinSesion,
                        };
                        let vista = VistaPuesto {
                            conectado: msg.conectado.unwrap_or(true),
                            motivo,
                            estacion: msg.estacion.clone().unwrap_or_default(),
                        };
                        bloqueo.mostrar_estado(vista);
                        log(&format!(
                            "estado recibido: bloqueado motivo={} conectado={:?} estacion={:?} -> ventana mostrada",
                            motivo_str(motivo),
                            msg.conectado,
                            msg.estacion
                        ));
                    }
                    EstadoPuesto::Desbloqueado => {
                        let vista = VistaPuesto {
                            conectado: msg.conectado.unwrap_or(true),
                            motivo: MotivoPantalla::SinSesion,
                            estacion: msg.estacion.clone().unwrap_or_default(),
                        };
                        bloqueo.mostrar_publicidad(vista, msg.sesion_inicio);
                        log(&format!(
                            "estado recibido: desbloqueado -> franja publicitaria (conectado={:?} estacion={:?})",
                            msg.conectado, msg.estacion
                        ));
                    }
                }
                ultimo_estado = Some(msg.estado);
                let ack = format!(
                    "{}\n",
                    serde_json::to_string(&ciber_agente::MensajeAck { ack: msg.estado })
                        .unwrap_or_else(|_| format!("{{\"ack\":\"{}\"}}", msg.estado.as_str()))
                );
                if let Err(e) = escritor.write_all(ack.as_bytes()).and_then(|_| escritor.flush()) {
                    log(&format!("no se pudo enviar ACK: {e}"));
                    break;
                }
            }
            // Pipe cortado: se conserva el último estado aplicado (no se oculta
            // ni se muestra nada por nuestra cuenta) y se reintenta conectar.
            log(&format!(
                "pipe desconectado; ultimo_estado={:?}; reintento en 2s",
                ultimo_estado
            ));
            std::thread::sleep(Duration::from_secs(2));
        }
    }
}

fn main() {
    #[cfg(windows)]
    win::ejecutar();
    #[cfg(not(windows))]
    {
        eprintln!("nice-panel-puesto solo está disponible en Windows");
        std::process::exit(2);
    }
}
