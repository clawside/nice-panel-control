#![forbid(unsafe_code)]
//! `ciber-tarifa` — cálculo de tarifa de Cyber Control.
//!
//! Regla de negocio (configurable, valores por defecto):
//! - 250 VES por cada bloque de 15 minutos.
//! - 5 minutos de tolerancia por bloque, acumulados: el bloque N cubre
//!   hasta `N*15 + 5` minutos → 20, 35, 50, 65, 80… Se cobran N bloques.
//! - 15, 16, 20 min → 250 | 21, 26, 30, 35 → 500 | 36, 50 → 750 | 60, 65 → 1.000.
//! - Sesión iniciada: mínimo 250 VES. Sin sesión: 0 VES.
//! - El cobro es por BLOQUE, no por minuto: en segundos, el bloque N cubre
//!   hasta `(N*15 + 5) * 60` s (20:00 = 1200 s; 20:01 = 1201 s ya es bloque 2).
//! - IMPORTES SIEMPRE EN ENTEROS (VES). Nunca se usa `f64` para dinero.
//!
//! La función matemática es `calculadora` pura y determinista: el servidor
//! (futuro) y el prototipo usan exactamente el mismo código.

use serde::{Deserialize, Serialize};

/// Tarifa en VES (entero) para un bloque de `minutos_bloque`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tarifa {
    /// Importe en VES por bloque. Entero, nunca float.
    pub precio_bloque_ves: u32,
    /// Minutos que cubre el bloque facturable.
    pub minutos_bloque: u32,
    /// Minutos de tolerancia añadidos al final de cada bloque.
    pub tolerancia_min: u32,
    /// Mínimo a cobrar si la sesión está iniciada (aunque dure < 1 bloque).
    pub minimo_ves: u32,
}

impl Default for Tarifa {
    fn default() -> Self {
        // Valores de negocio: 250 VES / 15 min / 5 min tolerancia / mínimo 250 VES.
        Tarifa {
            precio_bloque_ves: 250,
            minutos_bloque: 15,
            tolerancia_min: 5,
            minimo_ves: 250,
        }
    }
}

/// Límites sanos para una tarifa (validados en servidor y configuración).
pub const MAX_MINUTOS_BLOQUE: u32 = 24 * 60;
pub const MAX_TOLERANCIA_MIN: u32 = 24 * 60;
pub const MAX_PRECIO_VES: u32 = 10_000_000;
pub const MAX_MINIMO_VES: u32 = 10_000_000;

impl Tarifa {
    /// Ventana facturable de un bloque: bloque + tolerancia.
    pub fn minutos_por_bloque_facturado(&self) -> u32 {
        self.minutos_bloque.saturating_add(self.tolerancia_min)
    }

    /// Valida los parámetros de la tarifa. `minutos_bloque == 0` se rechaza
    /// (comportamiento indefinido: no habría bloque al que facturar).
    pub fn validar(&self) -> Result<(), &'static str> {
        if self.minutos_bloque == 0 {
            return Err("minutos_bloque debe ser mayor que 0");
        }
        if self.minutos_bloque > MAX_MINUTOS_BLOQUE {
            return Err("minutos_bloque excede el máximo razonable");
        }
        if self.tolerancia_min > MAX_TOLERANCIA_MIN {
            return Err("tolerancia_min excede el máximo razonable");
        }
        if self.precio_bloque_ves == 0 || self.precio_bloque_ves > MAX_PRECIO_VES {
            return Err("precio_bloque_ves fuera de rango");
        }
        if self.minimo_ves > MAX_MINIMO_VES {
            return Err("minimo_ves fuera de rango");
        }
        Ok(())
    }
}

/// Resultado del cálculo para una sesión en curso.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Consumo {
    /// Minutos transcurridos (el llamador los calcula; aquí no hay reloj).
    pub minutos: u32,
    /// Cantidad de bloques facturados (0 si no hay sesión).
    pub bloques: u32,
    /// Importe total a cobrar en VES (entero).
    pub importe_ves: u32,
}

/// Calcula los bloques e importe para `minutos` transcurridos.
///
/// `sesion_activa == false` ⇒ 0 VES, 0 bloques (una PC sin sesión cuesta 0).
/// `sesion_activa == true` ⇒ mínimo 1 bloque (250 VES por defecto).
///
/// Fórmula de bloques: el bloque N cubre hasta
/// `N * minutos_bloque + tolerancia_min` minutos (con 15/5: 20, 35, 50,
/// 65, 80…). Se cobra el menor N que cubra `minutos`; mínimo 1 bloque si la
/// sesión está activa.
pub fn calcular(tarifa: &Tarifa, sesion_activa: bool, minutos: u32) -> Consumo {
    if !sesion_activa {
        return Consumo {
            minutos,
            bloques: 0,
            importe_ves: 0,
        };
    }

    // Regla de negocio: cada bloque cuesta `precio_bloque_ves` y cubre
    // `minutos_bloque`; además, cada bloque acumula `tolerancia_min` de
    // gracia. Es decir, el bloque N cubre hasta N*minutos_bloque + tolerancia
    // (N=1 → 20, N=2 → 35, N=3 → 50, N=4 → 65 con 15/5).
    // El bloque N cubre hasta N*bloque + tolerancia. Menor N con
    // `minutos <= N*bloque + tolerancia` ⇔ `N = ceil((minutos - tolerancia)/bloque)`
    // con N >= 1. Fórmula O(1), sin bucle, con aritmética segura.
    let bloques = if minutos == 0 {
        1
    } else {
        let base = tarifa.minutos_bloque; // validada > 0 por `Tarifa::validar`
        let tol = tarifa.tolerancia_min;
        if minutos <= tol {
            1
        } else {
            let restante = (minutos - tol) as u64;
            let b = (base.max(1)) as u64;
            let n = restante.div_ceil(b); // 1..=u32::MAX
            n.clamp(1, u32::MAX as u64) as u32
        }
    };

    let importe_ves = bloques
        .saturating_mul(tarifa.precio_bloque_ves)
        .max(tarifa.minimo_ves);
    Consumo {
        minutos,
        bloques,
        importe_ves,
    }
}

/// Atajo: importe en VES de una sesión.
pub fn importe_ves(tarifa: &Tarifa, sesion_activa: bool, minutos: u32) -> u32 {
    calcular(tarifa, sesion_activa, minutos).importe_ves
}

/// Calcula bloques e importe a partir de SEGUNDOS transcurridos.
///
/// La tarifa es por bloques, no por minuto: los segundos sueltos no se cobran
/// hasta que se cruza el límite del bloque. El bloque N cubre hasta
/// `(N*minutos_bloque + tolerancia_min) * 60` segundos; el primer segundo de
/// propina cruza al bloque N+1. Se trabaja en enteros (sin `f64`).
///
/// El campo `minutos` del resultado es informativo: se calcula como
/// segundos / 60 (truncado) y **no** se usa para cobrar.
pub fn calcular_segundos(tarifa: &Tarifa, sesion_activa: bool, segundos: u64) -> Consumo {
    if !sesion_activa {
        return Consumo {
            minutos: 0,
            bloques: 0,
            importe_ves: 0,
        };
    }
    let minutos = (segundos / 60).min(u32::MAX as u64) as u32;
    if segundos == 0 {
        // Sesión recién iniciada: mínimo 1 bloque (250 VES con la tarifa base).
        let importe = tarifa.minimo_ves.max(tarifa.precio_bloque_ves);
        return Consumo {
            minutos: 0,
            bloques: 1,
            importe_ves: importe,
        };
    }
    // Menor N con `segundos <= (N*bloque + tolerancia)*60` ⇔
    // `N = ceil((segundos - tolerancia*60)/(bloque*60))` con N >= 1.
    // O(1), sin bucle, aritmética en u64 con saturación en u32::MAX.
    let seg_bloque = (tarifa.minutos_bloque.max(1) as u64).saturating_mul(60);
    let seg_tol = (tarifa.tolerancia_min as u64).saturating_mul(60);
    let bloques: u32 = if segundos <= seg_tol {
        1
    } else {
        let restante = segundos - seg_tol;
        let n = restante.div_ceil(seg_bloque); // u64
        n.clamp(1, u32::MAX as u64) as u32
    };
    let importe = bloques
        .saturating_mul(tarifa.precio_bloque_ves)
        .max(tarifa.minimo_ves);
    Consumo {
        minutos,
        bloques,
        importe_ves: importe,
    }
}

/// Atajo en segundos: importe en VES de una sesión.
pub fn importe_segundos(tarifa: &Tarifa, sesion_activa: bool, segundos: u64) -> u32 {
    calcular_segundos(tarifa, sesion_activa, segundos).importe_ves
}

/// Formatea un entero de VES para mostrarlo en la UI del panel.
/// (El panel también puede usar `Intl.NumberFormat`, pero centralizar la
/// etiqueta evita sorpresas de locale.)
pub fn formatear_bs(importe_ves: u32) -> String {
    let s = importe_ves.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    let bytes = s.as_bytes();
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(*b as char);
    }
    format!("Bs. {out}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t() -> Tarifa {
        Tarifa::default()
    }

    // --- Ejemplos exactos del enunciado -----------------------------------

    #[test]
    fn ejemplos_250_ves() {
        for m in [15, 16, 20] {
            assert_eq!(calcular(&t(), true, m).importe_ves, 250, "min={m}");
            assert_eq!(calcular(&t(), true, m).bloques, 1, "min={m}");
        }
    }

    #[test]
    fn ejemplos_500_ves() {
        for m in [21, 26, 30, 35] {
            assert_eq!(calcular(&t(), true, m).importe_ves, 500, "min={m}");
            assert_eq!(calcular(&t(), true, m).bloques, 2, "min={m}");
        }
    }

    #[test]
    fn ejemplos_750_ves() {
        for m in [36, 50] {
            assert_eq!(calcular(&t(), true, m).importe_ves, 750, "min={m}");
            assert_eq!(calcular(&t(), true, m).bloques, 3, "min={m}");
        }
    }

    #[test]
    fn ejemplos_1000_ves() {
        for m in [60, 65] {
            assert_eq!(calcular(&t(), true, m).importe_ves, 1000, "min={m}");
            assert_eq!(calcular(&t(), true, m).bloques, 4, "min={m}");
        }
    }

    // --- Límites exactos de cada bloque ----------------------------------
    // Con 15/5: bloque 1 = 0..=20, bloque 2 = 21..=35, bloque 3 = 36..=50,
    // bloque 4 = 51..=65, bloque 5 = 66..=80, etc.

    #[test]
    fn limite_20_a_21() {
        assert_eq!(importe_ves(&t(), true, 20), 250);
        assert_eq!(importe_ves(&t(), true, 21), 500);
    }

    #[test]
    fn limite_35_a_36() {
        assert_eq!(importe_ves(&t(), true, 35), 500);
        assert_eq!(importe_ves(&t(), true, 36), 750);
    }

    #[test]
    fn limite_50_a_51() {
        assert_eq!(importe_ves(&t(), true, 50), 750);
        assert_eq!(importe_ves(&t(), true, 51), 1000);
    }

    #[test]
    fn limite_65_a_66() {
        assert_eq!(importe_ves(&t(), true, 65), 1000);
        assert_eq!(importe_ves(&t(), true, 66), 1250);
    }

    // --- Límites exactos en SEGUNDOS (el cobro es por bloque, no por minuto) -
    // Con 15/5: bloque 1 llega hasta 20:00 (1200 s); 20:01 (1201 s) ya es
    // bloque 2. Bloque 2 llega hasta 35:00 (2100 s); 35:01 (2101 s) es bloque 3.

    #[test]
    fn segundos_limite_20_00() {
        // 20:00 justo = 1 bloque = 250 VES.
        assert_eq!(importe_segundos(&t(), true, 20 * 60), 250);
        assert_eq!(calcular_segundos(&t(), true, 1200).bloques, 1);
    }

    #[test]
    fn segundos_limite_20_01() {
        // 20:01 ya cruzó el límite → 2 bloques = 500 VES.
        assert_eq!(importe_segundos(&t(), true, 20 * 60 + 1), 500);
        assert_eq!(calcular_segundos(&t(), true, 1201).bloques, 2);
    }

    #[test]
    fn segundos_limite_35_00() {
        // 35:00 justo = 2 bloques = 500 VES.
        assert_eq!(importe_segundos(&t(), true, 35 * 60), 500);
        assert_eq!(calcular_segundos(&t(), true, 2100).bloques, 2);
    }

    #[test]
    fn segundos_limite_35_01() {
        // 35:01 ya cruzó el límite → 3 bloques = 750 VES.
        assert_eq!(importe_segundos(&t(), true, 35 * 60 + 1), 750);
        assert_eq!(calcular_segundos(&t(), true, 2101).bloques, 3);
    }

    #[test]
    fn segundos_por_minuto_no_cobra() {
        // 15:00 (900 s) es solo bloque 1: el precio no sube por minuto.
        assert_eq!(importe_segundos(&t(), true, 15 * 60), 250);
        // 05:00 (300 s) también es bloque 1 (mínimo).
        assert_eq!(importe_segundos(&t(), true, 5 * 60), 250);
        // 30:00 (1800 s) sigue en bloque 2 (límite 35:00).
        assert_eq!(importe_segundos(&t(), true, 30 * 60), 500);
    }

    #[test]
    fn segundos_sin_sesion_y_minimo() {
        assert_eq!(importe_segundos(&t(), false, 3600), 0);
        // Sesión iniciada con 0 s: mínimo 1 bloque.
        assert_eq!(importe_segundos(&t(), true, 0), 250);
        assert_eq!(calcular_segundos(&t(), true, 0).bloques, 1);
    }

    #[test]
    fn segundos_configurables() {
        let tr = Tarifa {
            precio_bloque_ves: 300,
            minutos_bloque: 15,
            tolerancia_min: 0,
            minimo_ves: 300,
        };
        // Sin tolerancia: 15:00 = 1 bloque; 15:01 = 2 bloques.
        assert_eq!(importe_segundos(&tr, true, 15 * 60), 300);
        assert_eq!(importe_segundos(&tr, true, 15 * 60 + 1), 600);
        // Con otra tolerancia (10 min): bloque 1 llega a 25:00.
        let tr2 = Tarifa {
            precio_bloque_ves: 250,
            minutos_bloque: 15,
            tolerancia_min: 10,
            minimo_ves: 250,
        };
        assert_eq!(importe_segundos(&tr2, true, 25 * 60), 250);
        assert_eq!(importe_segundos(&tr2, true, 25 * 60 + 1), 500);
    }

    #[test]
    fn segundos_satura_sin_overflow() {
        // Un valor enorme no desborda: satura el importe.
        let r = calcular_segundos(&t(), true, u64::MAX);
        assert_eq!(r.importe_ves, u32::MAX);
        assert!(r.bloques >= 1);
    }

    // --- Límites exactos al segundo pedidos para la fase 2 ---------------
    // 19:59 / 20:00 = bloque 1; 20:01 = bloque 2; 35:00 = bloque 2; 35:01 =
    // bloque 3; 65:00 = bloque 4; 65:01 = bloque 5.

    #[test]
    fn segundos_19_59_y_20_00() {
        assert_eq!(importe_segundos(&t(), true, 19 * 60 + 59), 250);
        assert_eq!(importe_segundos(&t(), true, 20 * 60), 250);
        assert_eq!(calcular_segundos(&t(), true, 19 * 60 + 59).bloques, 1);
        assert_eq!(calcular_segundos(&t(), true, 20 * 60).bloques, 1);
    }

    #[test]
    fn segundos_20_01_es_bloque_2() {
        assert_eq!(importe_segundos(&t(), true, 20 * 60 + 1), 500);
        assert_eq!(calcular_segundos(&t(), true, 20 * 60 + 1).bloques, 2);
    }

    #[test]
    fn segundos_35_00_y_35_01() {
        assert_eq!(importe_segundos(&t(), true, 35 * 60), 500);
        assert_eq!(calcular_segundos(&t(), true, 35 * 60).bloques, 2);
        assert_eq!(importe_segundos(&t(), true, 35 * 60 + 1), 750);
        assert_eq!(calcular_segundos(&t(), true, 35 * 60 + 1).bloques, 3);
    }

    #[test]
    fn segundos_65_00_y_65_01() {
        assert_eq!(importe_segundos(&t(), true, 65 * 60), 1000);
        assert_eq!(calcular_segundos(&t(), true, 65 * 60).bloques, 4);
        assert_eq!(importe_segundos(&t(), true, 65 * 60 + 1), 1250);
        assert_eq!(calcular_segundos(&t(), true, 65 * 60 + 1).bloques, 5);
    }

    #[test]
    fn segundos_cero_inactiva_y_cerca_de_cero() {
        assert_eq!(importe_segundos(&t(), false, 0), 0);
        assert_eq!(importe_segundos(&t(), false, 1), 0);
        assert_eq!(importe_segundos(&t(), false, 86_400), 0);
        // Sesión activa con 1 segundo: ya paga el mínimo de 1 bloque.
        assert_eq!(importe_segundos(&t(), true, 1), 250);
        assert_eq!(calcular_segundos(&t(), true, 1).bloques, 1);
    }

    #[test]
    fn formula_o1_equivale_a_barrido_de_bloques() {
        // La fórmula O(1) debe coincidir con el barrido para todo s razonable.
        let tr = t();
        let seg_bloque = 15u64 * 60;
        let seg_tol = 5u64 * 60;
        for s in (0..=(3 * 3600)).step_by(7) {
            let c = calcular_segundos(&tr, true, s);
            let esperado = if s <= seg_tol {
                1u32
            } else {
                (s - seg_tol).div_ceil(seg_bloque) as u32
            };
            assert_eq!(c.bloques, esperado, "s={s}");
        }
    }

    #[test]
    fn validar_rechaza_valores_invalidos() {
        assert!(t().validar().is_ok());
        let mut tr = t();
        tr.minutos_bloque = 0;
        assert!(tr.validar().is_err());
        let mut tr = t();
        tr.precio_bloque_ves = 0;
        assert!(tr.validar().is_err());
        let mut tr = t();
        tr.tolerancia_min = MAX_TOLERANCIA_MIN + 1;
        assert!(tr.validar().is_err());
        let mut tr = t();
        tr.minimo_ves = MAX_MINIMO_VES + 1;
        assert!(tr.validar().is_err());
    }

    #[test]
    fn minutos_y_segundos_coinciden_si_se_convierten() {
        for m in 0..=120u32 {
            assert_eq!(
                importe_ves(&t(), true, m),
                importe_segundos(&t(), true, m as u64 * 60),
                "m={m}"
            );
        }
    }

    #[test]
    fn segundos_coincide_con_minutos_en_limites() {
        // En cada minuto exacto, calcular_segundos = calcular(minutos) y el
        // primer segundo del minuto siguiente cruza el bloque.
        for &(min, imp_antes, imp_despues) in &[
            (20u32, 250u32, 500u32),
            (35, 500, 750),
            (50, 750, 1000),
            (65, 1000, 1250),
        ] {
            let seg = (min as u64) * 60;
            assert_eq!(importe_segundos(&t(), true, seg), imp_antes, "min={min}");
            assert_eq!(
                importe_segundos(&t(), true, seg + 1),
                imp_despues,
                "min={min}+1s"
            );
            assert_eq!(importe_ves(&t(), true, min), imp_antes);
        }
    }

    // --- Sin sesión y mínimo ----------------------------------------------

    #[test]
    fn sin_sesion_cuesta_cero() {
        for m in [0, 1, 15, 100, 500] {
            let c = calcular(&t(), false, m);
            assert_eq!(c.importe_ves, 0);
            assert_eq!(c.bloques, 0);
        }
    }

    #[test]
    fn sesion_iniciada_minimo_250() {
        // Una sesión recién iniciada (0 minutos) ya cuesta 1 bloque.
        let c = calcular(&t(), true, 0);
        assert_eq!(c.bloques, 1);
        assert_eq!(c.importe_ves, 250);
        // 1 minuto también paga el mínimo 250.
        let c1 = calcular(&t(), true, 1);
        assert_eq!(c1.bloques, 1);
        assert_eq!(c1.importe_ves, 250);
    }

    #[test]
    fn minimo_es_configurable() {
        let mut tr = t();
        tr.minimo_ves = 300;
        assert_eq!(calcular(&tr, true, 0).importe_ves, 300);
        assert_eq!(calcular(&tr, true, 15).importe_ves, 300);
        assert_eq!(calcular(&tr, true, 21).importe_ves, 500); // supera el mínimo
    }

    // --- Configuración de tarifa y tolerancia ------------------------------

    #[test]
    fn tarifa_configurable() {
        let tr = Tarifa {
            precio_bloque_ves: 300,
            minutos_bloque: 15,
            tolerancia_min: 0,
            minimo_ves: 300,
        };
        // Sin tolerancia los límites quedan en 15, 30, 45…
        assert_eq!(importe_ves(&tr, true, 15), 300);
        assert_eq!(importe_ves(&tr, true, 16), 600);
        assert_eq!(importe_ves(&tr, true, 30), 600);
        assert_eq!(importe_ves(&tr, true, 31), 900);
    }

    #[test]
    fn tolerancia_configurable() {
        let tr = Tarifa {
            precio_bloque_ves: 250,
            minutos_bloque: 15,
            tolerancia_min: 10,
            minimo_ves: 250,
        };
        // Con 15+10: bloque 1 = 25 min, bloque 2 = 40 min, bloque 3 = 55 min.
        assert_eq!(importe_ves(&tr, true, 25), 250);
        assert_eq!(importe_ves(&tr, true, 26), 500);
        assert_eq!(importe_ves(&tr, true, 40), 500);
        assert_eq!(importe_ves(&tr, true, 41), 750);
    }

    #[test]
    fn bloque_cero_no_panica() {
        let tr = Tarifa {
            precio_bloque_ves: 100,
            minutos_bloque: 0,
            tolerancia_min: 0,
            minimo_ves: 100,
        };
        // Con ambos en 0 el límite del bloque 1 es 0: 1 min cae en el bloque 2.
        // Lo importante es que no entra en bucle infinito y devuelve algo.
        let c = calcular(&tr, true, 5);
        assert!(c.bloques >= 1);
        assert!(c.importe_ves >= 100);
    }

    // --- Enteros y acotación ------------------------------------------------

    #[test]
    fn satura_sin_overflow() {
        let tr = Tarifa {
            precio_bloque_ves: 250,
            minutos_bloque: 15,
            tolerancia_min: 5,
            minimo_ves: 250,
        };
        let r = calcular(&tr, true, u32::MAX);
        assert!(r.importe_ves == u32::MAX, "debe saturar, no desbordar");
    }

    #[test]
    fn importe_es_entero_sin_floats() {
        // Los importes son múltiplos exactos de 250 en la configuración base.
        let mut prev = 0u32;
        for m in 0..=120u32 {
            let v = importe_ves(&t(), true, m);
            assert_eq!(v % 250, 0, "min={m} importe={v}");
            assert!(v >= prev, "monotonía: min={m}");
            prev = v;
        }
    }

    // --- Formato ------------------------------------------------------------

    #[test]
    fn formato_bs() {
        assert_eq!(formatear_bs(0), "Bs. 0");
        assert_eq!(formatear_bs(250), "Bs. 250");
        assert_eq!(formatear_bs(1000), "Bs. 1.000");
        assert_eq!(formatear_bs(1250), "Bs. 1.250");
    }

    #[test]
    fn serializacion_json_es_estable() {
        // Los campos son enteros: el JSON no debe mostrar decimales.
        let c = calcular(&t(), true, 21);
        let j = serde_json::to_string(&c).unwrap();
        assert_eq!(j, r#"{"minutos":21,"bloques":2,"importe_ves":500}"#);
    }
}

/// Formatea un importe en **céntimos** con dos decimales y separador de miles:
/// 12050 → "Bs. 120,50"; 25000 → "Bs. 250,00".
pub fn formatear_centavos(importe_centavos: u32) -> String {
    let entero = importe_centavos / 100;
    let cent = importe_centavos % 100;
    let s = entero.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    let bytes = s.as_bytes();
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(*b as char);
    }
    format!("Bs. {out},{cent:02}")
}
