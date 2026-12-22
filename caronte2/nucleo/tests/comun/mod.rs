#![allow(dead_code)]
//! Ayudas para las pruebas: carpetas temporales y un servidor que imita las nubes y Telegram.

use nucleo::modelo::nuevo_id;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tiny_http::{Header, Request, Response, Server};

pub struct Temporal(pub PathBuf);

impl Temporal {
    pub fn nueva() -> Self {
        let p = std::env::temp_dir().join(format!("caronte-prueba-{}", nuevo_id()));
        std::fs::create_dir_all(&p).unwrap();
        Temporal(p)
    }

    pub fn escribir(&self, rel: &str, datos: impl AsRef<[u8]>) -> PathBuf {
        let p = self.0.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, datos).unwrap();
        p
    }
}

impl Drop for Temporal {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn azar(n: usize) -> Vec<u8> {
    let mut v = vec![0u8; n];
    getrandom::fill(&mut v).unwrap();
    v
}

pub fn listar(p: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    v.sort();
    v
}

#[derive(Default)]
pub struct Nube {
    /// Dropbox: ruta -> contenido
    pub dropbox: BTreeMap<String, Vec<u8>>,
    sesiones: HashMap<String, Vec<u8>>,
    /// Drive: id -> (nombre, padre, contenido; None = carpeta)
    pub drive: BTreeMap<String, (String, String, Option<Vec<u8>>)>,
    subidas: HashMap<String, (Vec<u8>, String, String, usize)>,
    pub mensajes: Vec<String>,
    pub peticiones: Vec<String>,
    /// Las próximas N subidas de datos fallan con 503.
    pub fallar: usize,
    /// La próxima parte se recibe, pero la respuesta se pierde.
    pub perder_respuesta: bool,
    /// Los próximos N accesos responden 401.
    pub vencer: usize,
    pub sin_espacio: bool,
    pub corromper: bool,
    pub google_pendiente: usize,
    n: usize,
}

pub type Compartida = Arc<Mutex<Nube>>;

pub fn arrancar() -> (String, Compartida) {
    let s = Server::http("127.0.0.1:0").unwrap();
    let base = format!("http://{}", s.server_addr());
    let n: Compartida = Arc::default();
    let (n2, b2) = (n.clone(), base.clone());
    std::thread::spawn(move || {
        for mut r in s.incoming_requests() {
            let mut cuerpo = vec![];
            let _ = r.as_reader().read_to_end(&mut cuerpo);
            let (estado, cab, texto) = responder(&mut n2.lock().unwrap(), &r, cuerpo, &b2);
            let mut x = Response::from_string(texto).with_status_code(estado);
            for (k, v) in cab {
                x.add_header(Header::from_bytes(k, v.as_bytes()).unwrap());
            }
            let _ = r.respond(x);
        }
    });
    (base, n)
}

type Contestacion = (u16, Vec<(&'static str, String)>, String);

fn ok(v: Value) -> Contestacion {
    (200, vec![], v.to_string())
}

fn cab(r: &Request, n: &str) -> String {
    r.headers().iter().find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(n)).map(|h| h.value.as_str().to_string()).unwrap_or_default()
}

fn decodificar(s: &str) -> String {
    let (b, mut i, mut v) = (s.as_bytes(), 0, vec![]);
    while i < b.len() {
        if b[i] == b'%' {
            v.push(u8::from_str_radix(&s[i + 1..i + 3], 16).unwrap());
            i += 3;
        } else {
            v.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(v).unwrap()
}

fn suma_dropbox(d: &[u8]) -> String {
    let mut t = Sha256::new();
    d.chunks(4 << 20).for_each(|c| t.update(Sha256::digest(c)));
    nucleo::comprimir::hex(&t.finalize())
}

fn responder(n: &mut Nube, r: &Request, cuerpo: Vec<u8>, base: &str) -> Contestacion {
    let url = r.url().to_string();
    let metodo = r.method().to_string();
    let texto = String::from_utf8_lossy(&cuerpo).into_owned();
    n.peticiones.push(format!("{metodo} {url}"));
    let (ruta, consulta) = url.split_once('?').unwrap_or((&url, ""));
    n.n += 1;

    if let Some(m) = ruta.strip_prefix("/bot") {
        let (token, m) = m.split_once('/').unwrap();
        if token != "1:BUENO" {
            return (401, vec![], json!({"ok": false, "description": "Unauthorized"}).to_string());
        }
        if m == "getUpdates" {
            return ok(json!({"ok": true, "result": [{"message": {"chat": {"id": 7, "first_name": "Ana", "last_name": "Soporte"}}},
                {"message": {"chat": {"id": 7, "first_name": "Ana"}}}, {"my_chat_member": {"chat": {"id": -100, "title": "Sistemas"}}}]}));
        }
        let t = texto.split('&').find_map(|c| c.strip_prefix("text=")).unwrap_or("");
        n.mensajes.push(decodificar(t));
        return ok(json!({"ok": true, "result": {}}));
    }
    if ruta.ends_with("/token") {
        if texto.contains("device_code") {
            if n.google_pendiente > 0 {
                n.google_pendiente -= 1;
                return (428, vec![], json!({"error": "authorization_pending"}).to_string());
            }
            return ok(json!({"refresh_token": "PERMISO", "access_token": "A"}));
        }
        if texto.contains("authorization_code") {
            return if texto.contains("code=BIEN") && texto.contains("code_verifier=") {
                ok(json!({"refresh_token": "PERMISO", "access_token": "A"}))
            } else {
                (400, vec![], json!({"error_description": "code doesn't exist"}).to_string())
            };
        }
        return if texto.contains("refresh_token=PERMISO") { ok(json!({"access_token": "A"})) }
               else { (400, vec![], json!({"error": "invalid_grant"}).to_string()) };
    }
    if ruta == "/device/code" {
        return ok(json!({"device_code": "D", "user_code": "ABCD-1234", "verification_url": "https://google.com/device", "interval": 1}));
    }
    if cab(r, "Authorization") != "Bearer A" && !ruta.starts_with("/sesion/") {
        return (401, vec![], "{}".into());
    }
    if n.vencer > 0 {
        n.vencer -= 1;
        return (401, vec![], json!({"error": {".tag": "expired_access_token"}}).to_string());
    }
    if let Some(m) = ruta.strip_prefix("/2/") {
        return dropbox(n, m, r, cuerpo, &texto);
    }
    google(n, &metodo, ruta, consulta, r, cuerpo, &texto, base)
}

fn dropbox(n: &mut Nube, m: &str, r: &Request, cuerpo: Vec<u8>, texto: &str) -> Contestacion {
    let arg: Value = serde_json::from_str(&cab(r, "Dropbox-API-Arg")).unwrap_or(Value::Null);
    if m.starts_with("files/upload") {
        if n.sin_espacio {
            return (409, vec![], json!({"error_summary": "path/insufficient_space/.."}).to_string());
        }
        if n.fallar > 0 {
            n.fallar -= 1;
            return (503, vec![], "".into());
        }
    }
    let guardar = |n: &mut Nube, commit: &Value, mut d: Vec<u8>| {
        if n.corromper {
            d[0] ^= 1;
        }
        let p = commit["path"].as_str().unwrap().to_string();
        let v = json!({"path_display": p, "size": d.len(), "content_hash": suma_dropbox(&d)});
        n.dropbox.insert(p, d);
        ok(v)
    };
    match m {
        "users/get_current_account" => ok(json!({"email": "ana@empresa.com", "name": {"display_name": "Ana"}})),
        "users/get_space_usage" => ok(json!({"used": 1000, "allocation": {"allocated": 5000}})),
        "files/upload" => guardar(n, &arg, cuerpo),
        "files/upload_session/start" => {
            let id = format!("s{}", n.n);
            n.sesiones.insert(id.clone(), cuerpo);
            ok(json!({"session_id": id}))
        }
        "files/upload_session/append_v2" | "files/upload_session/finish" => {
            let id = arg["cursor"]["session_id"].as_str().unwrap().to_string();
            let tiene = n.sesiones[&id].len();
            if arg["cursor"]["offset"].as_u64() != Some(tiene as u64) {
                let e = json!({".tag": "incorrect_offset", "correct_offset": tiene});
                let e = if m.ends_with("finish") { json!({".tag": "lookup_failed", "lookup_failed": e}) } else { e };
                return (409, vec![], json!({"error": e, "error_summary": "incorrect_offset"}).to_string());
            }
            n.sesiones.get_mut(&id).unwrap().extend(cuerpo);
            if m.ends_with("finish") {
                let d = n.sesiones.remove(&id).unwrap();
                return guardar(n, &arg["commit"], d);
            }
            if std::mem::take(&mut n.perder_respuesta) {
                return (500, vec![], "".into());
            }
            ok(Value::Null)
        }
        "files/delete_v2" => {
            let p: Value = serde_json::from_str(texto).unwrap();
            match n.dropbox.remove(p["path"].as_str().unwrap()) {
                Some(_) => ok(json!({})),
                None => (409, vec![], json!({"error_summary": "path_lookup/not_found/"}).to_string()),
            }
        }
        _ => (404, vec![], "".into()),
    }
}

#[allow(clippy::too_many_arguments)]
fn google(n: &mut Nube, metodo: &str, ruta: &str, consulta: &str, r: &Request, cuerpo: Vec<u8>, texto: &str, base: &str) -> Contestacion {
    let meta = |id: &str, n: &Nube| {
        let (nombre, _, d) = &n.drive[id];
        let d = d.as_ref().unwrap();
        json!({"id": id, "name": nombre, "size": d.len().to_string(), "md5Checksum": nucleo::comprimir::hex(&md5::Md5::digest(d))})
    };
    if ruta == "/drive/v3/about" {
        return ok(json!({"user": {"emailAddress": "ana@gmail.com"}, "storageQuota": {"usage": "10", "limit": "100"}}));
    }
    if ruta == "/drive/v3/files" && metodo == "GET" {
        let q = decodificar(consulta.split('&').find_map(|c| c.strip_prefix("q=")).unwrap());
        let partes: Vec<&str> = q.split('\'').collect();
        let (nombre, padre, carpeta) = (partes[1], partes[3], !q.contains("!="));
        let f: Vec<Value> = n.drive.iter().filter(|(_, v)| v.0 == nombre && v.1 == padre && v.2.is_none() == carpeta)
            .map(|(id, v)| json!({"id": id, "name": v.0})).collect();
        return ok(json!({ "files": f }));
    }
    if ruta == "/drive/v3/files" {
        let m: Value = serde_json::from_str(texto).unwrap();
        let id = format!("c{}", n.n);
        n.drive.insert(id.clone(), (m["name"].as_str().unwrap().into(), m["parents"][0].as_str().unwrap().into(), None));
        return ok(json!({ "id": id }));
    }
    if let Some(id) = ruta.strip_prefix("/drive/v3/files/") {
        if metodo == "DELETE" {
            return if n.drive.remove(id).is_some() { (204, vec![], "".into()) } else { (404, vec![], "{}".into()) };
        }
        return ok(meta(id, n));
    }
    if ruta.starts_with("/upload/drive/v3/files") {
        if n.sin_espacio {
            return (403, vec![], json!({"error": {"message": "lleno", "errors": [{"reason": "storageQuotaExceeded"}]}}).to_string());
        }
        let m: Value = serde_json::from_str(texto).unwrap();
        let id = format!("u{}", n.n);
        let total = cab(r, "X-Upload-Content-Length").parse().unwrap();
        n.subidas.insert(id.clone(), (vec![], m["name"].as_str().unwrap().into(), m["parents"][0].as_str().unwrap().into(), total));
        return (200, vec![("Location", format!("{base}/sesion/{id}"))], "".into());
    }
    if let Some(id) = ruta.strip_prefix("/sesion/") {
        if n.fallar > 0 {
            n.fallar -= 1;
            return (503, vec![], "".into());
        }
        let rango = cab(r, "Content-Range");
        let total = n.subidas[id].3;
        if !rango.starts_with("bytes */") {
            let desde: usize = rango.trim_start_matches("bytes ").split('-').next().unwrap().parse().unwrap();
            assert_eq!(desde, n.subidas[id].0.len(), "posición equivocada");
            n.subidas.get_mut(id).unwrap().0.extend(cuerpo);
            if std::mem::take(&mut n.perder_respuesta) {
                return (500, vec![], "".into());
            }
        }
        let tiene = n.subidas[id].0.len();
        if tiene < total {
            let c = if tiene > 0 { vec![("Range", format!("bytes=0-{}", tiene - 1))] } else { vec![] };
            return (308, c, "".into());
        }
        let (mut d, nombre, padre, _) = n.subidas.remove(id).unwrap();
        if n.corromper {
            d[0] ^= 1;
        }
        n.drive.insert(id.into(), (nombre, padre, Some(d)));
        return ok(meta(id, n));
    }
    (404, vec![], "".into())
}
