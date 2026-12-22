# Pruebas manuales del prototipo (fase 1)

Datos simulados, sin servidor. Ejecutar en Linux (`npm run tauri dev`) y en
Windows cuando se compile allí.

## 1. Pruebas automáticas de la tarifa

```bash
cargo test -p ciber-tarifa
```

Debe pasar 18 tests. Cubren: ejemplos del enunciado, límites exactos
(20/21, 35/36, 50/51, 65/66), mínimo de sesión, cero sin sesión, tarifa,
tolerancia y mínimo configurables, saturación y formato.

## 2. Recorrido visual del panel

1. Abrir la ventana a 1366×768.
2. Verificar: barra lateral con **Panel**, **Historial**, **Configuración**;
   indicador «Servidor · demo sin conexión» y chip «Datos simulados»;
   resumen Libres/Ocupadas/Desconectadas/En curso; 4 tarjetas PC-01…PC-04.
3. En PC-01 pulsar **Iniciar sesión**: el estado pasa a *En uso*, el reloj
   arranca en 00:00 y el monto muestra `Bs. 250`.
4. Iniciar PC-02 y PC-03. Los relojes deben correr de forma independiente.
5. Pulsar **Finalizar** en PC-01: aparece el diálogo de confirmación con
   duración, bloques e importe. **Cancelar** deja todo igual. **Finalizar y
   cobrar** registra la sesión en el Historial.
6. En PC-04 pulsar el icono de desconectar: estado *Desconectada* con borde
   y etiqueta (no solo color). **Reconectar** la devuelve a Disponible.
7. Pulsar **Adelantar 5 min** varias veces con una PC en uso y comprobar que
   el monto salta en 20, 35, 50, 65… min según la tolerancia (bloque 2 a
   los 21 min).
8. Ir a **Historial**: aparece la sesión finalizada, con origen `demo`.
9. Ir a **Configuración**: cambiar «Precio por bloque» a 300 y **Aplicar
   tarifa**; la tabla de ejemplos y el panel deben reflejar los nuevos
   importes. **Restaurar** vuelve a 250/15/5. **Reiniciar datos de demo**
   deja todo como al inicio.
10. Cerrar y reabrir: la demo conserva la foto (localStorage), lo cual es
    intencional en fase 1.

## 3. Límites que deben verse en la UI

Con la tarifa por defecto, para una sesión activa:

| Minutos | Bloques | Importe |
|---|---|---|
| 0–20 | 1 | 250 |
| 21–35 | 2 | 500 |
| 36–50 | 3 | 750 |
| 51–65 | 4 | 1.000 |
| 66–80 | 5 | 1.250 |
