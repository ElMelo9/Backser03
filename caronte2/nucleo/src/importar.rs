//! Trae la configuración de CaronteSync 1.x (carontesync.ini y tokens.json).

use crate::error::{error, Contexto, R};
use crate::modelo::*;
use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, Default)]
pub struct Traido {
    pub cuenta: Option<Cuenta>,
    pub tarea: Option<Tarea>,
    pub telegram: Option<Telegram>,
}

pub fn leer(carpeta: &Path) -> R<Traido> {
    let carpeta = if carpeta.is_file() { carpeta.parent().unwrap_or(carpeta) } else { carpeta };
    let bytes = std::fs::read(carpeta.join("carontesync.ini")).con(|| format!("No hay un carontesync.ini en {}", carpeta.display()))?;
    let v = ini(&decodificar(&bytes));
    let g = |s: &str, k: &str| v.get(&(s.to_string(), k.to_string())).map(|x| x.trim().to_string()).unwrap_or_default();
    let si = |s: &str, k: &str, d: bool| match g(s, k).to_lowercase().as_str() {
        "" => d,
        x => ["si", "sí", "1", "true", "yes", "on"].contains(&x),
    };
    if g("general", "origen").is_empty() {
        return error("carontesync.ini no tiene la carpeta de origen");
    }
    let tokens: serde_json::Value = std::fs::read(carpeta.join("tokens.json")).ok()
        .and_then(|b| serde_json::from_slice(b.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&b)).ok()).unwrap_or_default();
    let google = g("general", "proveedor") == "gdrive";
    let (servicio, seccion, id, secreto) = if google {
        (Servicio::GoogleDrive, "gdrive", "client_id", "client_secret")
    } else {
        (Servicio::Dropbox, "dropbox", "app_key", "app_secret")
    };
    let cuenta = tokens[seccion]["refresh_token"].as_str().filter(|x| !x.is_empty()).map(|permiso| Cuenta {
        id: nuevo_id(), servicio, titular: String::new(), app_id: g(seccion, id), app_secreto: g(seccion, secreto), permiso: permiso.into(),
    });

    let dias = {
        let d = g("programacion", "dias").to_uppercase();
        ["LUN", "MAR", "MIE", "JUE", "VIE", "SAB", "DOM"].map(|x| d.contains(x))
    };
    let hora = Some(g("programacion", "hora")).filter(|h| crate::programador::hora(h).is_some()).unwrap_or("20:00".into());
    let horario = match g("programacion", "frecuencia").as_str() {
        "horas" => Horario::Horas { cada: g("programacion", "cada_horas").parse().unwrap_or(4).clamp(1, 168) },
        "semanal" if dias.contains(&true) => Horario::Dias { dias, hora },
        _ => Horario::Dias { dias: [true; 7], hora },
    };
    let tarea = Tarea {
        id: nuevo_id(),
        nombre: "Importada de CaronteSync 1".into(),
        // La 1.x copiaba solo ciertos archivos y puede seguir funcionando: se revisa antes de activarla.
        activa: false,
        origen: g("general", "origen"),
        horario,
        destinos: cuenta.iter().map(|c| Destino::Nube { id: nuevo_id(), cuenta: c.id.clone(), carpeta: g("general", "carpeta_remota") }).collect(),
        ..Default::default()
    };
    let telegram = (!g("telegram", "token").is_empty()).then(|| Telegram {
        token: g("telegram", "token"),
        chat_id: g("telegram", "chat_id"),
        errores: si("telegram", "avisar_errores", true),
        cada_copia: si("telegram", "avisar_exito", true),
        ..Default::default()
    });
    Ok(Traido { cuenta, tarea: Some(tarea), telegram })
}

fn decodificar(b: &[u8]) -> String {
    if let Some(r) = b.strip_prefix(b"\xff\xfe") {
        return String::from_utf16_lossy(&r.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>());
    }
    let b = b.strip_prefix(b"\xef\xbb\xbf").unwrap_or(b);
    // Sin marca y sin ser UTF-8: lo guardó el Bloc de notas en ANSI (latín).
    String::from_utf8(b.to_vec()).unwrap_or_else(|_| b.iter().map(|&c| c as char).collect())
}

fn ini(texto: &str) -> HashMap<(String, String), String> {
    let mut seccion = String::new();
    let mut v = HashMap::new();
    for l in texto.lines().map(str::trim) {
        if l.starts_with([';', '#']) || l.is_empty() {
            continue;
        }
        if let Some(s) = l.strip_prefix('[').and_then(|x| x.strip_suffix(']')) {
            seccion = s.trim().to_lowercase();
        } else if let Some((k, x)) = l.split_once('=') {
            v.insert((seccion.clone(), k.trim().to_lowercase()), x.trim().to_string());
        }
    }
    v
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn trae_lo_de_la_1x() {
        let d = std::env::temp_dir().join(format!("caronte-imp-{}", nuevo_id()));
        std::fs::create_dir_all(&d).unwrap();
        let ejemplo = "\u{feff}; comentario\r\n[general]\r\nproveedor = dropbox\r\norigen = D:\\Respaldos\\Día\r\ncarpeta_remota = /Respaldos/SQL\r\n\
            [dropbox]\r\napp_key = abc\r\napp_secret = xyz\r\n[telegram]\r\ntoken = 1:A\r\nchat_id = -100\r\navisar_exito = no\r\n\
            [programacion]\r\nfrecuencia = semanal\r\nhora = 03:30\r\ndias = LUN,VIE\r\n";
        std::fs::write(d.join("carontesync.ini"), ejemplo).unwrap();
        std::fs::write(d.join("tokens.json"), r#"{"dropbox":{"refresh_token":"R"}}"#).unwrap();
        let t = leer(&d).unwrap();
        let (c, tarea, tg) = (t.cuenta.unwrap(), t.tarea.unwrap(), t.telegram.unwrap());
        assert_eq!((c.permiso.as_str(), c.app_id.as_str(), c.app_secreto.as_str()), ("R", "abc", "xyz"));
        assert_eq!(tarea.origen, "D:\\Respaldos\\Día");
        assert!(!tarea.activa);
        assert_eq!(tarea.horario, Horario::Dias { dias: [true, false, false, false, true, false, false], hora: "03:30".into() });
        assert!(!tg.cada_copia && tg.errores);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
