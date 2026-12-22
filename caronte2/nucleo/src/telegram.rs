//! Avisos con un bot de Telegram.

use crate::error::{error, Fallo, R};
use crate::nube::{direcciones, reintentar, Http};
use crate::progreso::Progreso;
use serde_json::Value;

fn llamar(token: &str, metodo: &str, campos: &[(&str, &str)]) -> R<Value> {
    let r = Http::default().formulario(&format!("{}/bot{}/{metodo}", direcciones().telegram, token.trim()), campos)
        // El token va en la dirección: que no aparezca nunca en un mensaje.
        .map_err(|e| match e {
            Fallo::Temporal { mensaje, espera } => Fallo::Temporal { mensaje: mensaje.replace(token.trim(), "***"), espera },
            otro => otro,
        })?;
    let j = r.json();
    let que = j["description"].as_str().unwrap_or("sin detalle");
    match r.estado {
        200 if j["ok"] == true => Ok(j["result"].clone()),
        401 | 404 => error("Telegram no reconoce el token. Cópielo de nuevo desde @BotFather"),
        429 | 500.. => Err(Fallo::Temporal { mensaje: format!("Telegram respondió HTTP {}", r.estado),
                                             espera: j["parameters"]["retry_after"].as_u64() }),
        _ => error(format!("Telegram no aceptó el mensaje: {que}")),
    }
}

pub fn enviar(token: &str, chat: &str, texto: &str, progreso: &Progreso) -> R<()> {
    let texto: String = texto.chars().take(4000).collect();
    reintentar(progreso, || llamar(token, "sendMessage", &[("chat_id", chat), ("text", &texto), ("disable_web_page_preview", "true")]))
        .map(|_| ())
}

/// Conversaciones que escribieron al bot hace poco: (id, nombre).
pub fn chats(token: &str) -> R<Vec<(String, String)>> {
    let v = llamar(token, "getUpdates", &[])?;
    let mut salida: Vec<(String, String)> = vec![];
    for a in v.as_array().into_iter().flatten() {
        for clave in ["message", "edited_message", "channel_post", "my_chat_member"] {
            let c = &a[clave]["chat"];
            let Some(id) = c["id"].as_i64() else { continue };
            let nombre = c["title"].as_str().map(String::from).unwrap_or_else(|| {
                [c["first_name"].as_str(), c["last_name"].as_str()].into_iter().flatten().collect::<Vec<_>>().join(" ")
            });
            if !salida.iter().any(|x| x.0 == id.to_string()) {
                salida.push((id.to_string(), nombre));
            }
        }
    }
    Ok(salida)
}
