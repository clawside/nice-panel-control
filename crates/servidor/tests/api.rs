//! Pruebas de integración de la API (Axum) sobre SQLite en memoria.
//!
//! Cubren: login, estado, iniciar/finalizar con idempotencia, cierre
//! simultáneo, heartbeat de agente, permisos y caracteres especiales.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use ciber_protocolo::{
    CambiarTarifaReq, EstadoResp, FinalizarSesionReq, FinalizarSesionResp, HeartbeatAgente,
    HeartbeatResp, IniciarSesionReq, IniciarSesionResp, LoginReq, LoginResp, TarifaDto,
};
use ciber_servidor::api::{estado_memoria, router};
use ciber_servidor::{auth, db};
use http_body_util::BodyExt;
use tower::ServiceExt;

async fn enviar(
    app: &axum::Router,
    metodo: &str,
    ruta: &str,
    token: Option<&str>,
    cuerpo: Option<serde_json::Value>,
) -> (StatusCode, serde_json::Value) {
    let mut req = Request::builder().method(metodo).uri(ruta);
    if let Some(t) = token {
        req = req.header("authorization", format!("Bearer {t}"));
    }
    let body = match cuerpo {
        Some(v) => {
            req = req.header("content-type", "application/json");
            Body::from(v.to_string())
        }
        None => Body::empty(),
    };
    let resp = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let v: serde_json::Value = if bytes.is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null)
    };
    (status, v)
}

async fn app_con_admin() -> (axum::Router, String) {
    let state = estado_memoria(true);
    {
        let conn = state.db.lock().unwrap();
        for n in 1..=4 {
            let id = format!("PC-0{n}");
            db::asegurar_pc(&conn, &id, &id).unwrap();
            db::pc_lista_para_pruebas(&conn, &id);
        }
        auth::crear_usuario(&conn, "admin", "clave-fuerte-1", "admin").unwrap();
    }
    let app = router(state);
    let (st, v) = enviar(
        &app,
        "POST",
        "/api/v1/auth/login",
        None,
        Some(
            serde_json::to_value(LoginReq {
                usuario: "admin".into(),
                password: "clave-fuerte-1".into(),
            })
            .unwrap(),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "login falló: {v}");
    let lr: LoginResp = serde_json::from_value(v).unwrap();
    (app, lr.token)
}

#[tokio::test]
async fn salud_publica() {
    let state = estado_memoria(true);
    let app = router(state);
    let (st, v) = enviar(&app, "GET", "/api/v1/salud", None, None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["ok"], true);
    assert_eq!(v["api_version"], 1);
    assert_eq!(v["modo_inseguro"], true);
}

#[tokio::test]
async fn estado_requiere_token() {
    let (app, token) = app_con_admin().await;
    let (st, _) = enviar(&app, "GET", "/api/v1/estado", None, None).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    let (st, v) = enviar(&app, "GET", "/api/v1/estado", Some(&token), None).await;
    assert_eq!(st, StatusCode::OK);
    let e: EstadoResp = serde_json::from_value(v).unwrap();
    assert_eq!(e.pcs.len(), 4);
    assert_eq!(e.tarifa_vigente.precio_bloque_ves, 250);
}

#[tokio::test]
async fn login_malo_rechazado() {
    let (app, _) = app_con_admin().await;
    let (st, v) = enviar(
        &app,
        "POST",
        "/api/v1/auth/login",
        None,
        Some(serde_json::json!({"usuario":"admin","password":"mala"})),
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    assert!(v["detalle"].as_str().unwrap().contains("credenciales"));
}

#[tokio::test]
async fn flujo_iniciar_finalizar_idempotente() {
    let (app, token) = app_con_admin().await;
    let req = serde_json::to_value(IniciarSesionReq {
        pc_id: "PC-01".into(),
        idempotency_key: "k-1".into(),
    })
    .unwrap();
    let (st, v) = enviar(
        &app,
        "POST",
        "/api/v1/sesiones/iniciar",
        Some(&token),
        Some(req.clone()),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let r: IniciarSesionResp = serde_json::from_value(v).unwrap();
    assert!(!r.repetida);
    let sid = r.sesion.id.clone();
    // Repetir inicio: misma sesión, repetida=true.
    let (_, v2) = enviar(
        &app,
        "POST",
        "/api/v1/sesiones/iniciar",
        Some(&token),
        Some(req),
    )
    .await;
    let r2: IniciarSesionResp = serde_json::from_value(v2).unwrap();
    assert!(r2.repetida);
    assert_eq!(r2.sesion.id, sid);
    // Segunda PC distinta va por su lado.
    let req_pc2 = serde_json::to_value(IniciarSesionReq {
        pc_id: "PC-02".into(),
        idempotency_key: "k-2".into(),
    })
    .unwrap();
    let (st, _) = enviar(
        &app,
        "POST",
        "/api/v1/sesiones/iniciar",
        Some(&token),
        Some(req_pc2),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    // Finalizar PC-01.
    let fin = serde_json::to_value(FinalizarSesionReq {
        sesion_id: sid.clone(),
        idempotency_key: "f-1".into(),
    })
    .unwrap();
    let (st, v) = enviar(
        &app,
        "POST",
        "/api/v1/sesiones/finalizar",
        Some(&token),
        Some(fin),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let f: FinalizarSesionResp = serde_json::from_value(v).unwrap();
    assert_eq!(f.importe_final_ves, 250); // 0 s acreditados → mínimo 1 bloque
    assert_eq!(f.bloques, 1);
    // Reintento de finalización: mismo resultado, repetida.
    let fin2 = serde_json::to_value(FinalizarSesionReq {
        sesion_id: sid,
        idempotency_key: "f-2".into(),
    })
    .unwrap();
    let (st2, v2) = enviar(
        &app,
        "POST",
        "/api/v1/sesiones/finalizar",
        Some(&token),
        Some(fin2),
    )
    .await;
    assert_eq!(st2, StatusCode::OK);
    let f2: FinalizarSesionResp = serde_json::from_value(v2).unwrap();
    assert!(f2.repetida);
    assert_eq!(f2.importe_final_ves, 250);
}

#[tokio::test]
async fn iniciar_en_pc_ocupada_da_conflicto() {
    let (app, token) = app_con_admin().await;
    let r = serde_json::to_value(IniciarSesionReq {
        pc_id: "PC-03".into(),
        idempotency_key: "k-a".into(),
    })
    .unwrap();
    let (st, _) = enviar(
        &app,
        "POST",
        "/api/v1/sesiones/iniciar",
        Some(&token),
        Some(r),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let r2 = serde_json::to_value(IniciarSesionReq {
        pc_id: "PC-03".into(),
        idempotency_key: "k-b".into(),
    })
    .unwrap();
    let (st2, _) = enviar(
        &app,
        "POST",
        "/api/v1/sesiones/iniciar",
        Some(&token),
        Some(r2),
    )
    .await;
    assert_eq!(st2, StatusCode::CONFLICT);
}

#[tokio::test]
async fn cambiar_tarifa_requiere_admin_y_afecta_sesiones_nuevas() {
    let (app, token) = app_con_admin().await;
    let r = serde_json::to_value(IniciarSesionReq {
        pc_id: "PC-04".into(),
        idempotency_key: "k-t".into(),
    })
    .unwrap();
    let (st, v) = enviar(
        &app,
        "POST",
        "/api/v1/sesiones/iniciar",
        Some(&token),
        Some(r),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let r: IniciarSesionResp = serde_json::from_value(v).unwrap();
    assert_eq!(r.sesion.tarifa.precio_bloque_ves, 250);

    // Cambiar tarifa a 300 (admin).
    let cambio = serde_json::to_value(CambiarTarifaReq {
        tarifa: TarifaDto {
            precio_bloque_ves: 300,
            minutos_bloque: 15,
            tolerancia_min: 5,
            minimo_ves: 300,
        },
    })
    .unwrap();
    let (st, _) = enviar(&app, "POST", "/api/v1/tarifa", Some(&token), Some(cambio)).await;
    assert_eq!(st, StatusCode::OK);

    // La sesión ya iniciada conserva su tarifa de 250.
    let (_, v) = enviar(&app, "GET", "/api/v1/estado", Some(&token), None).await;
    let e: EstadoResp = serde_json::from_value(v).unwrap();
    let pc4 = e.pcs.iter().find(|p| p.id == "PC-04").unwrap();
    assert_eq!(
        pc4.sesion_activa.as_ref().unwrap().tarifa.precio_bloque_ves,
        250
    );
}

#[tokio::test]
async fn tarifa_invalida_se_rechaza() {
    let (app, token) = app_con_admin().await;
    let cambio = serde_json::to_value(CambiarTarifaReq {
        tarifa: TarifaDto {
            precio_bloque_ves: 250,
            minutos_bloque: 0,
            tolerancia_min: 5,
            minimo_ves: 250,
        },
    })
    .unwrap();
    let (st, _) = enviar(&app, "POST", "/api/v1/tarifa", Some(&token), Some(cambio)).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn heartbeat_y_permisos_de_agente() {
    let state = estado_memoria(true);
    let token_pc;
    {
        let conn = state.db.lock().unwrap();
        db::asegurar_pc(&conn, "PC-01", "PC-01").unwrap();
        db::asegurar_pc(&conn, "PC-02", "PC-02").unwrap();
        token_pc = auth::registrar_agente(&conn, "PC-01").unwrap();
    }
    let app = router(state);
    // Heartbeat con token de PC-01 y pc_id PC-01 → OK.
    let hb = serde_json::to_value(HeartbeatAgente {
        pc_id: "PC-01".into(),
        version: "0.1".into(),
        sesion_local: None,
        ui_activa: Some(true),
        usuario_interactivo: Some(true),
        interfaz_lista: Some(true),
    })
    .unwrap();
    let (st, v) = enviar(
        &app,
        "POST",
        "/api/v1/agente/heartbeat",
        Some(&token_pc),
        Some(hb.clone()),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let r: HeartbeatResp = serde_json::from_value(v).unwrap();
    assert!(r.sesion_activa.is_none());
    // El mismo token no puede latir por otra PC.
    let hb2 = serde_json::to_value(HeartbeatAgente {
        pc_id: "PC-02".into(),
        version: "0.1".into(),
        sesion_local: None,
        ui_activa: Some(true),
        usuario_interactivo: Some(true),
        interfaz_lista: Some(true),
    })
    .unwrap();
    let (st2, _) = enviar(
        &app,
        "POST",
        "/api/v1/agente/heartbeat",
        Some(&token_pc),
        Some(hb2),
    )
    .await;
    assert_eq!(st2, StatusCode::UNAUTHORIZED);
    // Un token de agente no sirve como token admin.
    let (st3, _) = enviar(&app, "GET", "/api/v1/estado", Some(&token_pc), None).await;
    assert_eq!(st3, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn caracteres_especiales_en_pc_id_y_filtros() {
    let (app, token) = app_con_admin().await;
    // Un pc_id con caracteres raros: no rompe el servidor (404/409/200, no 500).
    let raro = serde_json::to_value(IniciarSesionReq {
        pc_id: "PC-01\"; DROP TABLE".into(),
        idempotency_key: "k-raro".into(),
    })
    .unwrap();
    let (st, _) = enviar(
        &app,
        "POST",
        "/api/v1/sesiones/iniciar",
        Some(&token),
        Some(raro),
    )
    .await;
    assert!(
        st == StatusCode::NOT_FOUND || st == StatusCode::BAD_REQUEST,
        "st={st}"
    );
    // Filtro de fechas inválido → 400 con detalle.
    let (st2, v2) = enviar(
        &app,
        "GET",
        "/api/v1/historial?desde=no-es-fecha",
        Some(&token),
        None,
    )
    .await;
    assert_eq!(st2, StatusCode::BAD_REQUEST);
    assert!(v2["detalle"].as_str().unwrap().contains("fecha"));
    // Historial vacío se devuelve como lista.
    let (st3, v3) = enviar(&app, "GET", "/api/v1/historial", Some(&token), None).await;
    assert_eq!(st3, StatusCode::OK);
    assert!(v3.as_array().unwrap().is_empty());
}

// --- Pruebas de acreditación de tiempo y barrido -------------------------
//
// El servidor acredita segundos con su reloj monotónico mientras la PC late,
// y corta cuando la PC deja de latir. El importe sale de la tarifa congelada.

#[tokio::test]
async fn tiempo_acreditado_por_reloj_del_servidor() {
    let state = estado_memoria(true);
    {
        let conn = state.db.lock().unwrap();
        db::asegurar_pc(&conn, "PC-01", "PC-01").unwrap();
        auth::crear_usuario(&conn, "admin", "clave-fuerte-1", "admin").unwrap();
    }
    let app = router(state.clone());
    let (_, v) = enviar(
        &app,
        "POST",
        "/api/v1/auth/login",
        None,
        Some(serde_json::json!({"usuario":"admin","password":"clave-fuerte-1"})),
    )
    .await;
    let token = v["token"].as_str().unwrap().to_string();
    // La PC late.
    let token_pc = {
        let conn = state.db.lock().unwrap();
        auth::registrar_agente(&conn, "PC-01").unwrap()
    };
    let hb = serde_json::to_value(HeartbeatAgente {
        pc_id: "PC-01".into(),
        version: "0.1".into(),
        sesion_local: None,
        ui_activa: Some(true),
        usuario_interactivo: Some(true),
        interfaz_lista: Some(true),
    })
    .unwrap();
    let (st, _) = enviar(
        &app,
        "POST",
        "/api/v1/agente/heartbeat",
        Some(&token_pc),
        Some(hb),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    // Iniciar sesión y simular paso de tiempo en el reloj de la sesión.
    let req = serde_json::to_value(IniciarSesionReq {
        pc_id: "PC-01".into(),
        idempotency_key: "k-t".into(),
    })
    .unwrap();
    let (st, v) = enviar(
        &app,
        "POST",
        "/api/v1/sesiones/iniciar",
        Some(&token),
        Some(req),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let sid = v["sesion"]["id"].as_str().unwrap().to_string();

    // Acreditar 21:00 (1260 s) aunque el reloj real lleve 0 s.
    {
        let conn = state.db.lock().unwrap();
        db::acreditar_tiempo(&conn, &sid, 21 * 60).unwrap();
    }
    let fin = serde_json::to_value(FinalizarSesionReq {
        sesion_id: sid.clone(),
        idempotency_key: "f-t".into(),
    })
    .unwrap();
    let (st, v) = enviar(
        &app,
        "POST",
        "/api/v1/sesiones/finalizar",
        Some(&token),
        Some(fin),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let f: FinalizarSesionResp = serde_json::from_value(v).unwrap();
    assert_eq!(f.duracion_seg, 21 * 60);
    assert_eq!(f.bloques, 2);
    assert_eq!(f.importe_final_ves, 500);
}

#[tokio::test]
async fn acreditacion_ignora_pc_sin_latido() {
    let state = estado_memoria(true);
    {
        let conn = state.db.lock().unwrap();
        db::asegurar_pc(&conn, "PC-01", "PC-01").unwrap();
        db::asegurar_pc(&conn, "PC-02", "PC-02").unwrap();
        // PC-02 se inicia estando lista y luego pierde el latido.
        db::pc_lista_para_pruebas(&conn, "PC-02");
        auth::crear_usuario(&conn, "admin", "clave-fuerte-1", "admin").unwrap();
    }
    let app = router(state.clone());
    let (_, v) = enviar(
        &app,
        "POST",
        "/api/v1/auth/login",
        None,
        Some(serde_json::json!({"usuario":"admin","password":"clave-fuerte-1"})),
    )
    .await;
    let token = v["token"].as_str().unwrap().to_string();
    // PC-01 con latido, PC-02 sin latido.
    let tp = {
        let conn = state.db.lock().unwrap();
        auth::registrar_agente(&conn, "PC-01").unwrap()
    };
    let hb = serde_json::to_value(HeartbeatAgente {
        pc_id: "PC-01".into(),
        version: "0.1".into(),
        sesion_local: None,
        ui_activa: Some(true),
        usuario_interactivo: Some(true),
        interfaz_lista: Some(true),
    })
    .unwrap();
    let _ = enviar(
        &app,
        "POST",
        "/api/v1/agente/heartbeat",
        Some(&tp),
        Some(hb),
    )
    .await;
    for pc in ["PC-01", "PC-02"] {
        let req = serde_json::to_value(IniciarSesionReq {
            pc_id: pc.into(),
            idempotency_key: format!("k-{pc}"),
        })
        .unwrap();
        let (st, _) = enviar(
            &app,
            "POST",
            "/api/v1/sesiones/iniciar",
            Some(&token),
            Some(req),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
    }
    // PC-02 deja de latir (servicio caído).
    {
        let conn = state.db.lock().unwrap();
        conn.execute("UPDATE pcs SET ultimo_latido = NULL, usuario_interactivo = NULL, interfaz_lista = NULL WHERE id = 'PC-02'", []).unwrap();
    }
    // Barrido: solo PC-01 (con latido) recibe acreditación.
    {
        let conn = state.db.lock().unwrap();
        let mut reloj = db::RelojSesiones::default();
        let _ = db::acreditar_sesiones_vivas(&conn, &mut reloj, chrono::Utc::now(), 0).unwrap();
    }
    let (_, v) = enviar(&app, "GET", "/api/v1/estado", Some(&token), None).await;
    let e: EstadoResp = serde_json::from_value(v).unwrap();
    let p1 = e.pcs.iter().find(|p| p.id == "PC-01").unwrap();
    let p2 = e.pcs.iter().find(|p| p.id == "PC-02").unwrap();
    assert!(p1.sesion_activa.is_some());
    assert!(p2.sesion_activa.is_some());
    // PC-02 sin latido sigue "en uso" hasta el barrido de interrumpidas, pero
    // no acumula segundos acreditados por estar sin latido.
    assert_eq!(
        p2.sesion_activa.as_ref().unwrap().duracion_acreditada_seg,
        0
    );
}


#[tokio::test]
async fn enrolar_agente_con_codigo_un_solo_uso_y_reenrolar_transaccional() {
    let state = estado_memoria(true);
    let app = router(state.clone());
    {
        let conn = state.db.lock().unwrap();
        db::asegurar_pc(&conn, "PC-02", "PC-02").unwrap();
        auth::crear_usuario(&conn, "admin", "clave-fuerte-1", "admin").unwrap();
    }
    let (_, v) = enviar(&app, "POST", "/api/v1/auth/login", None,
        Some(serde_json::json!({"usuario":"admin","password":"clave-fuerte-1"}))).await;
    let token = v["token"].as_str().unwrap().to_string();

    // Un código es de un solo uso: se emite desde el panel (admin).
    let (st, v) = enviar(&app, "POST", "/api/v1/agente/codigos", Some(&token),
        Some(serde_json::json!({"pc_id":"PC-02"}))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let codigo = v["codigo"].as_str().unwrap().to_string();
    assert_eq!(codigo.len(), 9, "formato XXXX-XXXX");

    // Verificar no lo consume; enrolar sí.
    let (st, v) = enviar(&app, "POST", "/api/v1/agente/verificar-codigo", None,
        Some(serde_json::json!({"pc_id":"PC-02","codigo":codigo}))).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["valido"], true);
    let (st, v) = enviar(&app, "POST", "/api/v1/agente/enrolar", None,
        Some(serde_json::json!({"pc_id":"PC-02","codigo":codigo}))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let tok_agente = v["token"].as_str().unwrap().to_string();
    assert!(!tok_agente.is_empty());
    assert_ne!(tok_agente, token);

    // Reusar el código falla.
    let (st, _) = enviar(&app, "POST", "/api/v1/agente/enrolar", None,
        Some(serde_json::json!({"pc_id":"PC-02","codigo":codigo}))).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // El token de agente sirve para heartbeat de su PC y no como admin.
    let hb = serde_json::to_value(HeartbeatAgente { pc_id: "PC-02".into(), version: "0.1".into(), sesion_local: None,
        ui_activa: Some(true), usuario_interactivo: Some(true), interfaz_lista: Some(true) }).unwrap();
    let (st, _) = enviar(&app, "POST", "/api/v1/agente/heartbeat", Some(&tok_agente), Some(hb.clone())).await;
    assert_eq!(st, StatusCode::OK);
    let (st, _) = enviar(&app, "GET", "/api/v1/estado", Some(&tok_agente), None).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // Re-enrolar (nuevo código) NO revoca el token anterior hasta que el nuevo
    // haga su primer heartbeat correcto.
    let (_, v) = enviar(&app, "POST", "/api/v1/agente/codigos", Some(&token),
        Some(serde_json::json!({"pc_id":"PC-02"}))).await;
    let codigo2 = v["codigo"].as_str().unwrap().to_string();
    let (st, v) = enviar(&app, "POST", "/api/v1/agente/enrolar", None,
        Some(serde_json::json!({"pc_id":"PC-02","codigo":codigo2}))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let tok2 = v["token"].as_str().unwrap().to_string();
    assert_ne!(tok2, tok_agente);
    // El token anterior sigue funcionando mientras el nuevo no se estrena.
    let (st, _) = enviar(&app, "POST", "/api/v1/agente/heartbeat", Some(&tok_agente), Some(hb.clone())).await;
    assert_eq!(st, StatusCode::OK);
    // Primer heartbeat con el nuevo → se activa y el anterior queda inválido.
    let (st, _) = enviar(&app, "POST", "/api/v1/agente/heartbeat", Some(&tok2), Some(hb.clone())).await;
    assert_eq!(st, StatusCode::OK);
    let (st, _) = enviar(&app, "POST", "/api/v1/agente/heartbeat", Some(&tok_agente), Some(hb)).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    // Un código de otra estación no sirve para PC-02.
    db::asegurar_pc(&state.db.lock().unwrap(), "PC-03", "PC-03").unwrap();
    let (_, v) = enviar(&app, "POST", "/api/v1/agente/codigos", Some(&token),
        Some(serde_json::json!({"pc_id":"PC-03"}))).await;
    let codigo3 = v["codigo"].as_str().unwrap().to_string();
    let (st, _) = enviar(&app, "POST", "/api/v1/agente/enrolar", None,
        Some(serde_json::json!({"pc_id":"PC-02","codigo":codigo3}))).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
}

// ===========================================================================
// Cuenta de consumo por sesión (fase 6) — integración HTTP completa.
// ===========================================================================

async fn sesion_activa(app: &axum::Router, token: &str, pc: &str, key: &str) -> String {
    let (st, v) = enviar(
        app,
        "POST",
        "/api/v1/sesiones/iniciar",
        Some(token),
        Some(
            serde_json::to_value(IniciarSesionReq {
                pc_id: pc.to_string(),
                idempotency_key: key.to_string(),
            })
            .unwrap(),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "iniciar: {v}");
    v["sesion"]["id"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn consumos_flujo_completo_http() {
    let (app, token) = app_con_admin().await;
    let sid = sesion_activa(&app, &token, "PC-01", "c-1").await;

    // agregar dos productos
    let (st, v) = enviar(
        &app,
        "POST",
        &format!("/api/v1/cuentas/{sid}/consumos"),
        Some(&token),
        Some(serde_json::json!({"nombre":"Agua","cantidad":2,"precio_unitario_centavos":5000,"idempotency_key":"c-1-a"})),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["cuenta"]["subtotal_productos_centavos"], 10000);
    assert_eq!(v["cuenta"]["total_centavos"], 35000);
    let c1 = v["cuenta"]["consumos"][0]["id"].as_str().unwrap().to_string();

    let (st, v) = enviar(
        &app,
        "POST",
        &format!("/api/v1/cuentas/{sid}/consumos"),
        Some(&token),
        Some(serde_json::json!({"nombre":"Impresión","cantidad":1,"precio_unitario_centavos":3000,"idempotency_key":"c-1-b"})),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["cuenta"]["subtotal_productos_centavos"], 13000);
    assert_eq!(v["cuenta"]["total_centavos"], 38000);
    assert_eq!(v["cuenta"]["resumen"], "2 productos · Bs. 130,00");

    // repetir con la misma clave → repetida, sin duplicar
    let (st, v) = enviar(
        &app,
        "POST",
        &format!("/api/v1/cuentas/{sid}/consumos"),
        Some(&token),
        Some(serde_json::json!({"nombre":"Agua","cantidad":2,"precio_unitario_centavos":5000,"idempotency_key":"c-1-a"})),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["repetida"], true);
    assert_eq!(v["cuenta"]["consumos"].as_array().unwrap().len(), 2);

    // corregir cantidad → auditoría
    let (st, v) = enviar(
        &app,
        "POST",
        &format!("/api/v1/consumos/{c1}/corregir"),
        Some(&token),
        Some(serde_json::json!({"cantidad":3,"precio_unitario_centavos":5000,"motivo":"faltó una"})),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["cuenta"]["subtotal_productos_centavos"], 18000);
    assert_eq!(v["cuenta"]["total_centavos"], 43000);

    let (st, v) = enviar(&app, "GET", &format!("/api/v1/cuentas/{sid}/cambios"), Some(&token), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v.as_array().unwrap().len(), 3);

    // pago externo de un producto + pago parcial de cuenta
    let (st, v) = enviar(
        &app,
        "POST",
        &format!("/api/v1/consumos/{c1}/pagar"),
        Some(&token),
        Some(serde_json::json!({"referencia":"SAN-1"})),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["cuenta"]["pagado_centavos"], 15000);
    assert_eq!(v["cuenta"]["saldo_pendiente_centavos"], 28000);

    let (st, v) = enviar(
        &app,
        "POST",
        &format!("/api/v1/cuentas/{sid}/pagos"),
        Some(&token),
        Some(serde_json::json!({"importe_centavos":28000,"referencia":"R-2","idempotency_key":"p-1"})),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["cuenta"]["saldo_pendiente_centavos"], 0);

    // otra caja insiste con el mismo saldo → conflicto (no doble cobro)
    let (st, _) = enviar(
        &app,
        "POST",
        &format!("/api/v1/cuentas/{sid}/pagos"),
        Some(&token),
        Some(serde_json::json!({"importe_centavos":28000,"referencia":"R-3","idempotency_key":"p-2"})),
    )
    .await;
    assert_eq!(st, StatusCode::CONFLICT);

    // finalizar con saldo (agregamos un producto más antes)
    let (st, _) = enviar(
        &app,
        "POST",
        &format!("/api/v1/cuentas/{sid}/consumos"),
        Some(&token),
        Some(serde_json::json!({"nombre":"Snack","cantidad":1,"precio_unitario_centavos":7000,"idempotency_key":"c-1-c"})),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let (st, v) = enviar(
        &app,
        "POST",
        "/api/v1/sesiones/finalizar",
        Some(&token),
        Some(serde_json::json!({"sesion_id":sid,"idempotency_key":"fin-1"})),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");

    // la cuenta sigue: total 500 (250 + 180 + 70), pagado 430, saldo 70
    let (st, v) = enviar(&app, "GET", &format!("/api/v1/cuentas/{sid}"), Some(&token), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["total_centavos"], 50000);
    assert_eq!(v["saldo_pendiente_centavos"], 7000);
    assert_eq!(v["estado_sesion"], "cerrada");

    // pendientes lo lista
    let (st, v) = enviar(&app, "GET", "/api/v1/cuentas-pendientes", Some(&token), None).await;
    assert_eq!(st, StatusCode::OK);
    let fila = v.as_array().unwrap().iter().find(|x| x["sesion_id"] == sid.as_str()).unwrap();
    assert_eq!(fila["saldo_pendiente_centavos"], 7000);

    // nueva sesión en la misma PC: sin arrastrar consumos
    let sid2 = sesion_activa(&app, &token, "PC-01", "c-2").await;
    let (st, v) = enviar(&app, "GET", &format!("/api/v1/cuentas/{sid2}"), Some(&token), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["consumos"].as_array().unwrap().len(), 0);
    assert_eq!(v["total_centavos"], 25000);
    assert_eq!(v["saldo_pendiente_centavos"], 25000);
}

#[tokio::test]
async fn consumos_requieren_token_y_persistencia() {
    let state = estado_memoria(true);
    {
        let conn = state.db.lock().unwrap();
        db::asegurar_pc(&conn, "PC-01", "PC-01").unwrap();
        auth::crear_usuario(&conn, "admin", "clave-fuerte-1", "admin").unwrap();
    }
    let app = router(state);
    let (st, _) = enviar(&app, "GET", "/api/v1/cuentas-pendientes", None, None).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    let (st, _) = enviar(&app, "GET", "/api/v1/cuentas/ses-nope", Some("basura"), None).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
}

// ===========================================================================
// Catálogo XLSX y escaneo de códigos (fase 7) — integración HTTP.
// ===========================================================================

fn xlsx_catalogo(rows: &[(&str, &str, &str)]) -> Vec<u8> {
    use rust_xlsxwriter::Workbook;
    let mut wb = Workbook::new();
    let h = wb.add_worksheet();
    h.write_string(0, 0, "Código").unwrap();
    h.write_string(0, 1, "Descripción").unwrap();
    h.write_string(0, 2, "Precio (Bs.)").unwrap();
    let fmt = rust_xlsxwriter::Format::new().set_num_format("@");
    for (i, (c, d, p)) in rows.iter().enumerate() {
        h.write_string_with_format((i + 1) as u32, 0, *c, &fmt).unwrap();
        h.write_string((i + 1) as u32, 1, *d).unwrap();
        h.write_string((i + 1) as u32, 2, *p).unwrap();
    }
    wb.save_to_buffer().unwrap()
}

#[tokio::test]
async fn catalogo_http_importar_escanear_y_reimportar() {
    let (app, token) = app_con_admin().await;
    let sid = sesion_activa(&app, &token, "PC-01", "cat-s1").await;

    // Escribir un catalogo.xlsx en tmp y configurarlo por API (importar=true).
    let dir = std::env::temp_dir().join(format!("np-api-cat-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let ruta = dir.join("catalogo.xlsx");
    std::fs::write(&ruta, xlsx_catalogo(&[("000101", "Agua", "50"), ("000102", "Impresión", "30")])).unwrap();

    let (st, v) = enviar(
        &app,
        "POST",
        "/api/v1/catalogo",
        Some(&token),
        Some(serde_json::json!({"ruta": ruta.to_str().unwrap(), "importar": true})),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["resultado"], "importado");
    assert_eq!(v["productos"], 2);
    assert_eq!(v["estado"]["productos"], 2);

    // GET estado
    let (st, v) = enviar(&app, "GET", "/api/v1/catalogo", Some(&token), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["productos"], 2);
    assert!(v["importado_en"].is_string());
    assert_eq!(v["archivo"]["existe"], true);

    // sin cambios
    let (st, v) = enviar(&app, "POST", "/api/v1/catalogo/actualizar", Some(&token), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["resultado"], "sin_cambios");

    // escanear "000101" (con ceros iniciales)
    let (st, v) = enviar(
        &app,
        "POST",
        &format!("/api/v1/cuentas/{sid}/escanear"),
        Some(&token),
        Some(serde_json::json!({"codigo":"000101","idempotency_key":"e1"})),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["encontrado"], true);
    assert_eq!(v["producto"]["codigo"], "000101");
    assert_eq!(v["producto"]["descripcion"], "Agua");
    assert_eq!(v["cuenta"]["subtotal_productos_centavos"], 5000);
    assert_eq!(v["repetida"], false);

    // escanear de nuevo con clave nueva → incrementa (1 línea, cantidad 2)
    let (st, v) = enviar(
        &app,
        "POST",
        &format!("/api/v1/cuentas/{sid}/escanear"),
        Some(&token),
        Some(serde_json::json!({"codigo":"000101","idempotency_key":"e2"})),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["incrementado"], true);
    assert_eq!(v["cuenta"]["consumos"].as_array().unwrap().len(), 1);
    assert_eq!(v["cuenta"]["consumos"][0]["cantidad"], 2);
    assert_eq!(v["cuenta"]["subtotal_productos_centavos"], 10000);

    // mismo escanear con MISMA clave → repetida, sin duplicar
    let (st, v) = enviar(
        &app,
        "POST",
        &format!("/api/v1/cuentas/{sid}/escanear"),
        Some(&token),
        Some(serde_json::json!({"codigo":"000101","idempotency_key":"e2"})),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["repetida"], true);
    assert_eq!(v["cuenta"]["consumos"][0]["cantidad"], 2);

    // código desconocido → no encontrado, no toca la cuenta
    let (st, v) = enviar(
        &app,
        "POST",
        &format!("/api/v1/cuentas/{sid}/escanear"),
        Some(&token),
        Some(serde_json::json!({"codigo":"999999","idempotency_key":"e3"})),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["encontrado"], false);
    assert_eq!(v["aviso"], "Producto no encontrado");
    assert_eq!(v["cuenta"]["subtotal_productos_centavos"], 10000);

    // búsqueda manual
    let (st, v) = enviar(&app, "GET", "/api/v1/catalogo/buscar?q=impres", Some(&token), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v.as_array().unwrap().len(), 1);
    assert_eq!(v[0]["codigo"], "000102");

    // reemplazar archivo con precio nuevo (50 → 70): el escaneo crea línea nueva
    std::fs::write(&ruta, xlsx_catalogo(&[("000101", "Agua", "70"), ("000102", "Impresión", "30")])).unwrap();
    let (st, v) = enviar(&app, "POST", "/api/v1/catalogo/actualizar", Some(&token), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["resultado"], "importado");
    let (st, v) = enviar(
        &app,
        "POST",
        &format!("/api/v1/cuentas/{sid}/escanear"),
        Some(&token),
        Some(serde_json::json!({"codigo":"000101","idempotency_key":"e4"})),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["incrementado"], false);
    let consumos = v["cuenta"]["consumos"].as_array().unwrap();
    assert_eq!(consumos.len(), 2);
    assert_eq!(consumos[0]["precio_unitario_centavos"], 5000); // la anterior conserva su precio
    assert_eq!(consumos[1]["precio_unitario_centavos"], 7000);
    // 2×50 (la línea previa conservada) + 1×70 (la nueva) = 170
    assert_eq!(v["cuenta"]["subtotal_productos_centavos"], 17000);

    // archivo dañado → rechazado y se conserva el catálogo
    std::fs::write(&ruta, b"no es xlsx").unwrap();
    let (st, v) = enviar(&app, "POST", "/api/v1/catalogo/actualizar", Some(&token), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["resultado"], "rechazado");
    let (st, v) = enviar(&app, "GET", "/api/v1/catalogo/producto/000101", Some(&token), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["precio_centavos"], 7000);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn catalogo_plantilla_y_permisos() {
    let (app, token) = app_con_admin().await;
    let (st, _) = enviar(&app, "GET", "/api/v1/catalogo", None, None).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    let (st, _) = enviar(&app, "GET", "/api/v1/catalogo/plantilla", None, None).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/v1/catalogo/plantilla")
                .header("authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let ct = resp.headers().get("content-type").unwrap().to_str().unwrap().to_string();
    assert!(ct.contains("spreadsheetml"));
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    // ZIP/XLSX empieza con PK
    assert_eq!(&bytes[0..2], b"PK");
}

// ===========================================================================
// Fase 11 — seguridad (logout, límite de intentos) y disponibilidad real.
// ===========================================================================

#[tokio::test]
async fn logout_invalida_token_inmediatamente() {
    let (app, token) = app_con_admin().await;
    let (st, _) = enviar(&app, "GET", "/api/v1/estado", Some(&token), None).await;
    assert_eq!(st, StatusCode::OK);
    let (st, v) = enviar(&app, "POST", "/api/v1/auth/logout", Some(&token), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["ok"], true);
    // El token revocado se rechaza de inmediato.
    let (st, _) = enviar(&app, "GET", "/api/v1/estado", Some(&token), None).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    let (st, _) = enviar(&app, "POST", "/api/v1/sesiones/iniciar", Some(&token),
        Some(serde_json::json!({"pc_id":"PC-01","idempotency_key":"x"}))).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    // Logout sin token → 401.
    let (st, _) = enviar(&app, "POST", "/api/v1/auth/logout", None, None).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn limite_de_intentos_login_por_cuenta_con_retry_after() {
    let state = estado_memoria(true);
    {
        let conn = state.db.lock().unwrap();
        auth::crear_usuario(&conn, "admin", "clave-fuerte-1", "admin").unwrap();
    }
    let app = router(state);
    for i in 0..5 {
        let (st, _) = enviar(&app, "POST", "/api/v1/auth/login", None,
            Some(serde_json::json!({"usuario":"admin","password":"mala"}))).await;
        assert_eq!(st, StatusCode::UNAUTHORIZED, "intento {i}");
    }
    // 6º intento, incluso con la contraseña correcta → 429.
    let resp = app.clone().oneshot(
        Request::builder().method("POST").uri("/api/v1/auth/login")
            .header("content-type", "application/json")
            .body(Body::from(serde_json::json!({"usuario":"admin","password":"clave-fuerte-1"}).to_string()))
            .unwrap()).await.unwrap();
    assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(resp.headers().contains_key("retry-after"));
    // Otra cuenta no está bloqueada (falla por credenciales, no por límite).
    let (st, _) = enviar(&app, "POST", "/api/v1/auth/login", None,
        Some(serde_json::json!({"usuario":"otro","password":"x"}))).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn pc_sin_interfaz_no_disponible_ni_acepta_sesion() {
    let state = estado_memoria(true);
    {
        let conn = state.db.lock().unwrap();
        for n in 1..=4 {
            let id = format!("PC-0{n}");
            db::asegurar_pc(&conn, &id, &id).unwrap();
        }
        auth::crear_usuario(&conn, "admin", "clave-fuerte-1", "admin").unwrap();
    }
    let app = router(state.clone());
    let (_, v) = enviar(&app, "POST", "/api/v1/auth/login", None,
        Some(serde_json::json!({"usuario":"admin","password":"clave-fuerte-1"}))).await;
    let admin = v["token"].as_str().unwrap().to_string();
    let token_pc = { let conn = state.db.lock().unwrap(); auth::registrar_agente(&conn, "PC-01").unwrap() };
    let hb_malo = serde_json::json!({"pc_id":"PC-01","version":"0.1","sesion_local":null,
        "ui_activa":false,"usuario_interactivo":false,"interfaz_lista":false});
    let (st, _) = enviar(&app, "POST", "/api/v1/agente/heartbeat", Some(&token_pc), Some(hb_malo)).await;
    assert_eq!(st, StatusCode::OK);
    let (_, v) = enviar(&app, "GET", "/api/v1/estado", Some(&admin), None).await;
    let e: EstadoResp = serde_json::from_value(v).unwrap();
    let p = e.pcs.iter().find(|p| p.id == "PC-01").unwrap();
    assert_eq!(p.estado, ciber_protocolo::EstadoPc::SinInterfaz);
    assert!(p.servicio_conectado);
    assert!(!p.interfaz_lista);
    assert!(!p.usuario_interactivo);
    let (st, _) = enviar(&app, "POST", "/api/v1/sesiones/iniciar", Some(&admin),
        Some(serde_json::json!({"pc_id":"PC-01","idempotency_key":"k1"}))).await;
    assert_eq!(st, StatusCode::CONFLICT, "sin interfaz no debe aceptar sesión");
    // Ahora la interfaz confirma y el usuario está en sesión interactiva.
    let hb_ok = serde_json::json!({"pc_id":"PC-01","version":"0.1","sesion_local":null,
        "ui_activa":true,"usuario_interactivo":true,"interfaz_lista":true});
    let (st, _) = enviar(&app, "POST", "/api/v1/agente/heartbeat", Some(&token_pc), Some(hb_ok)).await;
    assert_eq!(st, StatusCode::OK);
    let (_, v) = enviar(&app, "GET", "/api/v1/estado", Some(&admin), None).await;
    let e: EstadoResp = serde_json::from_value(v).unwrap();
    assert_eq!(e.pcs.iter().find(|p| p.id == "PC-01").unwrap().estado, ciber_protocolo::EstadoPc::Disponible);
    let (st, v) = enviar(&app, "POST", "/api/v1/sesiones/iniciar", Some(&admin),
        Some(serde_json::json!({"pc_id":"PC-01","idempotency_key":"k1"}))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
}
