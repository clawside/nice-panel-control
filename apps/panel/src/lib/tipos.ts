// Tipos compartidos del prototipo (FASE 1: datos simulados).

export type EstadoPC = "disponible" | "en_uso" | "desconectada";

export interface PC {
  id: number;
  nombre: string; // "PC-01"
  estado: EstadoPC;
  /** Marca de tiempo (ms epoch) en que se inició la sesión. null si no hay. */
  inicioSesion: number | null;
  /** Última señal de vida de la PC (ms epoch). Simulada. */
  ultimoLatido: number | null;
}

export interface Tarifa {
  precio_bloque_ves: number;
  minutos_bloque: number;
  tolerancia_min: number;
  minimo_ves: number;
}

export interface Consumo {
  minutos: number;
  bloques: number;
  importe_ves: number;
}

export interface SesionHistorial {
  id: number;
  pc: string;
  inicio: number;
  fin: number;
  minutos: number;
  importe_ves: number;
  simulada: boolean;
}
