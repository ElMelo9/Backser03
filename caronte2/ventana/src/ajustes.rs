//! Pantalla de ajustes y vinculación de cuentas.

use crate::*;
use nucleo::modelo::*;
use nucleo::texto;
use slint::{ModelRc, SharedString, VecModel};

pub fn conectar(c: &Ctx, v: &Principal) {
    let a = v.global::<App>();
    a.set_al_iniciar(sistema::al_iniciar());
    a.set_animar(sistema::animar());
    let w = c.v.clone();
    a.on_cambiar_animar(move |si| {
        if let (Err(e), Some(v)) = (sistema::poner_animar(si), w.upgrade()) {
            v.global::<App>().set_animar(!si);
            avisar(&v, &e, true);
        }
    });

    // --- Cuentas ---
    let x = c.clone();
    a.on_quitar_cuenta(move |id| x.pedir(Peticion::BorrarCuenta(id.into()), |c, v, _| {
        avisar(v, "Cuenta quitada.", false);
        c.recargar();
    }));
    let w = c.v.clone();
    a.on_abrir_vinculo(move || {
        let Some(v) = w.upgrade() else { return };
        let a = v.global::<App>();
        a.set_v_error("".into());
        a.set_v_app("".into());
        a.set_v_secreto("".into());
        a.set_v_respuesta("".into());
        a.set_vinculo(1);
    });
    let w = c.v.clone();
    a.on_cerrar_vinculo(move || if let Some(v) = w.upgrade() { v.global::<App>().set_vinculo(0) });
    let x = c.clone();
    a.on_seguir_vinculo(move || {
        let Some(v) = x.v.upgrade() else { return };
        let a = v.global::<App>();
        let servicio = if a.get_v_servicio() == 0 { Servicio::Dropbox } else { Servicio::GoogleDrive };
        let p = Peticion::IniciarVinculo { servicio, app: a.get_v_app().into(), secreto: a.get_v_secreto().into() };
        a.set_v_error("".into());
        a.set_ocupado(true);
        x.aparte(move || pedir(&p), |c, v, r| {
            let a = v.global::<App>();
            a.set_ocupado(false);
            match r {
                Ok(Respuesta::Vinculo { url, codigo, intervalo }) => {
                    a.set_v_url(url.into());
                    let google = !codigo.is_empty();
                    a.set_v_codigo(codigo.into());
                    a.set_vinculo(2);
                    if google {
                        esperar_google(c, intervalo.max(1));
                    }
                }
                Ok(_) => {}
                Err(e) => a.set_v_error(e.to_string().into()),
            }
        });
    });
    let x = c.clone();
    a.on_terminar_vinculo(move || {
        let Some(v) = x.v.upgrade() else { return };
        let a = v.global::<App>();
        let codigo = a.get_v_respuesta().trim().to_string();
        if codigo.is_empty() {
            return a.set_v_error("Pegue el código que le muestra Dropbox.".into());
        }
        a.set_v_error("".into());
        a.set_ocupado(true);
        x.aparte(move || pedir(&Peticion::CompletarVinculo { codigo }), |c, v, r| {
            v.global::<App>().set_ocupado(false);
            vinculada(c, v, r);
        });
    });
    let w = c.v.clone();
    a.on_abrir_pagina(move || {
        if let Some(v) = w.upgrade() {
            if sistema::abrir(&v.global::<App>().get_v_url()).is_err() {
                avisar(&v, "No se pudo abrir el navegador. Copie la dirección y ábrala en otro equipo.", true);
            }
        }
    });
    let w = c.v.clone();
    a.on_copiar_pagina(move || {
        if let Some(v) = w.upgrade() {
            use slint::platform::Clipboard;
            slint::private_unstable_api::re_exports::WindowInner::from_pub(v.window()).context().platform()
                .set_clipboard_text(&v.global::<App>().get_v_url(), Clipboard::DefaultClipboard);
            avisar(&v, "Dirección copiada.", false);
        }
    });

    // --- Telegram ---
    let x = c.clone();
    a.on_detectar_chats(move || {
        let Some(v) = x.v.upgrade() else { return };
        let token = token(&v.global::<App>());
        x.pedir(Peticion::ChatsTelegram { token }, |c, v, r| {
            let Respuesta::Chats(l) = r else { return };
            if l.is_empty() {
                return avisar(v, "El bot todavía no recibió mensajes. Escríbale algo desde Telegram y vuelva a pulsar Detectar.", true);
            }
            let a = v.global::<App>();
            a.set_tg_chats(ModelRc::new(VecModel::from(l.iter().map(|x| SharedString::from(x.1.as_str())).collect::<Vec<_>>())));
            a.set_tg_chat(0);
            avisar(v, if l.len() == 1 { "Conversación encontrada. Pulse Guardar." } else { "Elija a quién avisar en la lista y pulse Guardar." }, false);
            c.m.lock().unwrap().chats = l;
        });
    });
    let x = c.clone();
    a.on_probar_telegram(move || {
        let Some(v) = x.v.upgrade() else { return };
        let a = v.global::<App>();
        let Some((chat, _)) = chat(&x, &a) else { return avisar(&v, "Elija primero a quién avisar. Pulse Detectar.", true) };
        x.pedir(Peticion::ProbarTelegram { token: token(&a), chat }, |_, v, _| avisar(v, "Mensaje enviado. Revise Telegram.", false));
    });

    // --- Lo demás ---
    let x = c.clone();
    a.on_examinar_temporal(move || {
        let Some(v) = x.v.upgrade() else { return };
        editor::elegir_carpeta(&x, "Carpeta temporal", v.global::<App>().get_temporal().into(), |_, v, r| v.global::<App>().set_temporal(r.into()));
    });
    let x = c.clone();
    a.on_guardar_ajustes(move || {
        let Some(v) = x.v.upgrade() else { return };
        let a = v.global::<App>();
        let (chat_id, chat_nombre) = chat(&x, &a).unwrap_or_default();
        let telegram = Telegram {
            token: token(&a), chat_id, chat_nombre, errores: a.get_tg_errores(), atrasos: a.get_tg_atrasos(), disco: a.get_tg_disco(),
            resumen_diario: a.get_tg_diario(), cada_copia: a.get_tg_todas(),
        };
        let ajustes = nucleo::modelo::Ajustes {
            limitar_subida: a.get_limitar(), limite_mbps: a.get_limite().trim().parse().unwrap_or(0), carpeta_temporal: a.get_temporal().trim().into(),
        };
        x.pedir(Peticion::GuardarAjustes { telegram, ajustes }, |c, v, _| {
            avisar(v, "Ajustes guardados.", false);
            v.global::<App>().set_tg_token("".into());
            c.recargar();
        });
    });
    let w = c.v.clone();
    a.on_cambiar_inicio(move |si| {
        if let (Err(e), Some(v)) = (sistema::poner_al_iniciar(si), w.upgrade()) {
            v.global::<App>().set_al_iniciar(!si);
            avisar(&v, &e, true);
        }
    });
    let x = c.clone();
    a.on_importar(move || {
        editor::elegir_carpeta(&x, "Carpeta de CaronteSync 1.x (la que tiene carontesync.ini)", String::new(), |c, _, r| {
            c.pedir(Peticion::Importar1x(r), |c, v, r| {
                if let Respuesta::Texto(t) = r {
                    avisar(v, &t, false);
                }
                c.recargar();
            });
        });
    });
    let x = c.clone();
    a.on_guardar_archivo(move || {
        x.pedir(Peticion::Exportar, |c, _, r| {
            let Respuesta::Config(cfg) = r else { return };
            c.aparte(move || {
                let p = rfd::FileDialog::new().set_title("Guardar la configuración").set_file_name("caronte-configuracion.json").add_filter("Configuración", &["json"]).save_file()?;
                let t = serde_json::to_vec_pretty(&cfg).unwrap_or_default();
                Some(std::fs::write(&p, t).map(|_| p).map_err(|e| e.to_string()))
            }, |_, v, r| match r {
                Some(Ok(p)) => avisar(v, &format!("Guardada en {}", p.display()), false),
                Some(Err(e)) => avisar(v, &format!("No se pudo guardar: {e}"), true),
                None => {}
            });
        });
    });
    let x = c.clone();
    a.on_cargar_archivo(move || {
        x.aparte(|| {
            let p = rfd::FileDialog::new().set_title("Cargar una configuración").add_filter("Configuración", &["json"]).pick_file()?;
            Some(std::fs::read(&p).map_err(|e| e.to_string())
                .and_then(|b| serde_json::from_slice::<Config>(&b).map_err(|_| "El archivo no es una configuración de CaronteSync.".into())))
        }, |c, v, r| match r {
            Some(Ok(cfg)) => c.pedir(Peticion::Cargar(cfg), |c, v, _| {
                avisar(v, "Configuración cargada. Revise las claves y las cuentas de nube.", false);
                c.recargar();
            }),
            Some(Err(e)) => avisar(v, &e, true),
            None => {}
        });
    });
    let w = c.v.clone();
    a.on_abrir_registro(move || {
        let r = nucleo::plataforma::carpeta_datos().join("registro.log");
        if let (Err(_), Some(v)) = (std::fs::File::open(&r).map_err(|e| e.to_string()).and_then(|_| sistema::abrir(&r.to_string_lossy())), w.upgrade()) {
            avisar(&v, &format!("Solo un administrador puede abrirlo: {}", r.display()), true);
        }
    });
}

fn token(a: &App) -> String {
    let t = a.get_tg_token();
    if t.trim().is_empty() && a.get_tg_token_guardado() { SIN_CAMBIOS.into() } else { t.trim().into() }
}

fn chat(c: &Ctx, a: &App) -> Option<(String, String)> {
    c.m.lock().unwrap().chats.get(usize::try_from(a.get_tg_chat()).ok()?).cloned()
}

/// Google no avisa: hay que preguntar hasta que el usuario acepte en su página.
fn esperar_google(c: &Ctx, intervalo: u64) {
    let c = c.clone();
    slint::Timer::single_shot(Duration::from_secs(intervalo), move || {
        let Some(v) = c.v.upgrade() else { return };
        if v.global::<App>().get_vinculo() != 2 {
            return;
        }
        c.aparte(|| pedir(&Peticion::CompletarVinculo { codigo: String::new() }), move |c, v, r| match r {
            Ok(Respuesta::Pendiente) => esperar_google(c, intervalo),
            r => vinculada(c, v, r),
        });
    });
}

fn vinculada(c: &Ctx, v: &Principal, r: R<Respuesta>) {
    let a = v.global::<App>();
    match r {
        Ok(Respuesta::Cuenta { titular, .. }) => {
            a.set_vinculo(0);
            avisar(v, &format!("Cuenta vinculada: {titular}"), false);
            c.recargar();
        }
        Ok(_) => {}
        Err(e) => a.set_v_error(e.to_string().into()),
    }
}

pub fn mostrar(c: &Ctx, v: &Principal) {
    let a = v.global::<App>();
    let cfg = c.m.lock().unwrap().config.clone();
    let t = &cfg.telegram;
    a.set_tg_token_guardado(!t.token.is_empty());
    let mut chats = vec![];
    if !t.chat_id.is_empty() {
        chats.push((t.chat_id.clone(), if t.chat_nombre.is_empty() { t.chat_id.clone() } else { t.chat_nombre.clone() }));
    }
    a.set_tg_chats(ModelRc::new(VecModel::from(chats.iter().map(|x| SharedString::from(x.1.as_str())).collect::<Vec<_>>())));
    a.set_tg_chat(if chats.is_empty() { -1 } else { 0 });
    c.m.lock().unwrap().chats = chats;
    a.set_tg_errores(t.errores);
    a.set_tg_atrasos(t.atrasos);
    a.set_tg_disco(t.disco);
    a.set_tg_diario(t.resumen_diario);
    a.set_tg_todas(t.cada_copia);
    a.set_limitar(cfg.ajustes.limitar_subida);
    a.set_limite(cfg.ajustes.limite_mbps.to_string().into());
    a.set_temporal(cfg.ajustes.carpeta_temporal.as_str().into());

    a.set_cuentas_nombres(ModelRc::new(VecModel::from(cfg.cuentas.iter().map(|x| SharedString::from(editor::nombre_cuenta(x))).collect::<Vec<_>>())));
    let filas: Vec<FilaCuenta> = cfg.cuentas.iter().map(|x| FilaCuenta {
        id: x.id.as_str().into(), nombre: x.servicio.nombre().into(), titular: x.titular.as_str().into(), estado: "Vinculada".into(), espacio: "".into(), color: 4,
    }).collect();
    a.set_cuentas(ModelRc::new(VecModel::from(filas)));
    for (i, x) in cfg.cuentas.iter().enumerate() {
        let id = x.id.clone();
        c.aparte(move || (pedir(&Peticion::EspacioCuenta(id.clone())), id), move |_, v, (r, id)| {
            use slint::Model;
            let m = v.global::<App>().get_cuentas();
            let Some(mut f) = m.row_data(i).filter(|f| f.id == id.as_str()) else { return };
            match r {
                Ok(Respuesta::Cuenta { usado, total: Some(t), .. }) => {
                    let libre = t.saturating_sub(usado);
                    f.espacio = format!("Libres {} de {}", texto::tamano(libre), texto::tamano(t)).into();
                    (f.estado, f.color) = if libre < t / 50 { ("Queda poco espacio".into(), 1) } else { ("Vinculada".into(), 0) };
                }
                Ok(_) => f.color = 0,
                Err(e) => (f.estado, f.color) = (e.to_string().into(), 2),
            }
            m.set_row_data(i, f);
        });
    }
}
