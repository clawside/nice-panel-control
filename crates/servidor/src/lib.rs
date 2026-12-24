//! `ciber-servidor` — librería del servidor de Nice Panel Control (fase 2).
//!
//! Piezas: `db` (SQLite), `auth` (usuarios/contraseñas/sesiones admin y
//! tokens de agente) y `api` (HTTP). Por ahora está implementada la capa de
//! datos; la API HTTP se añade a continuación.

pub mod api;
pub mod auth;
pub mod catalogo;
pub mod consumos;
pub mod db;
pub mod limite;
