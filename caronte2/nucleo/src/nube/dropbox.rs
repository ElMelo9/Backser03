use super::*;
use base64::prelude::*;
use serde_json::json;
use sha2::{Digest, Sha256};

pub struct Dropbox {
    http: Http,
    app: String,
    secreto: String,
    permiso: String,
    acceso: Mutex<Option<String>>,
}

impl Dropbox {
    pub fn nuevo(c: &Cuenta) -> Self {
        Dropbox { http: Http::default(), app: c.app_id.clone(), secreto: c.app_secreto.clone(),
                  permiso: c.permiso.clone(), acceso: Mutex::new(None) }
    }

    /// Primer paso para vincular: dirección que abre el usuario, y el verificador (PKCE)
    /// que hay que presentar después. Con PKCE no hace falta el App secret.
    pub fn iniciar_vinculo(app: &str) -> (String, String) {
        let mut b = [0u8; 48];
        getrandom::fill(&mut b).expect("el sistema no da números aleatorios");
        let verificador = BASE64_URL_SAFE_NO_PAD.encode(b);
        let reto = BASE64_URL_SAFE_NO_PAD.encode(Sha256::digest(verificador.as_bytes()));
        let url = format!("{}/oauth2/authorize?client_id={}&response_type=code&token_access_type=offline&code_challenge={reto}&code_challenge_method=S256",
                          direcciones().dropbox_web, codificar(app.trim()));
        (url, verificador)
    }

    pub fn completar_vinculo(app: &str, codigo: &str, verificador: &str) -> R<String> {
        let r = Http::default().formulario(&format!("{}/oauth2/token", direcciones().dropbox_api), &[
            ("code", codigo.trim()), ("grant_type", "authorization_code"), ("client_id", app.trim()), ("code_verifier", verificador)])?;
        match r.json()["refresh_token"].as_str() {
            Some(t) if r.estado == 200 => Ok(t.into()),
            _ => error(format!("Dropbox no aceptó el código: {}", mensaje(&r))),
        }
    }

    fn acceso(&self) -> R<String> {
        if let Some(a) = self.acceso.lock().unwrap().clone() {
            return Ok(a);
        }
        let mut campos = vec![("grant_type", "refresh_token"), ("refresh_token", self.permiso.as_str()), ("client_id", self.app.as_str())];
        if !self.secreto.is_empty() {
            campos.push(("client_secret", &self.secreto));
        }
        let r = self.http.formulario(&format!("{}/oauth2/token", direcciones().dropbox_api), &campos)?;
        revisar(&r, "Dropbox")?;
        match r.json()["access_token"].as_str() {
            Some(t) if r.estado == 200 => {
                *self.acceso.lock().unwrap() = Some(t.into());
                Ok(t.into())
            }
            _ => error(format!("Dropbox ya no acepta el permiso ({}). Vuelva a vincular la cuenta en Ajustes", mensaje(&r))),
        }
    }

    /// Una petición autorizada. Si el permiso temporal venció, pide otro y repite una vez.
    fn llamar<'c>(&self, url: &str, extra: &[(&str, &str)], cuerpo: &dyn Fn() -> R<Cuerpo<'c>>) -> R<Respuesta> {
        for vuelta in 0..2 {
            let auto = format!("Bearer {}", self.acceso()?);
            let mut cab = vec![("Authorization", auto.as_str())];
            cab.extend_from_slice(extra);
            let r = self.http.pedir("POST", url, &cab, cuerpo()?)?;
            if r.estado == 401 && vuelta == 0 && !r.texto.contains("missing_scope") {
                *self.acceso.lock().unwrap() = None;
                continue;
            }
            if r.texto.contains("missing_scope") {
                return error(format!("la app de Dropbox no tiene el permiso «{}». Márquelo en Permissions, pulse Submit y vuelva a vincular la cuenta",
                                     r.json()["error"]["required_scope"].as_str().unwrap_or("files.content.write")));
            }
            revisar(&r, "Dropbox")?;
            return Ok(r);
        }
        unreachable!()
    }

    fn api(&self, ruta: &str, cuerpo: &str, progreso: &Progreso) -> R<Respuesta> {
        let url = format!("{}/2/{ruta}", direcciones().dropbox_api);
        reintentar(progreso, || self.llamar(&url, &[("Content-Type", "application/json")], &|| Ok(Cuerpo::Texto(cuerpo))))
    }

    fn contenido(&self, ruta: &str, arg: &Value, s: &Subida, desde: u64, largo: u64) -> R<Respuesta> {
        let url = format!("{}/2/{ruta}", direcciones().dropbox_contenido);
        let arg = ascii(arg);
        reintentar(s.progreso, || self.llamar(&url,
            &[("Content-Type", "application/octet-stream"), ("Dropbox-API-Arg", &arg)],
            &|| parte(s.ruta, desde, largo, s.progreso, s.limite)))
    }
}

/// La cabecera Dropbox-API-Arg debe ir en ASCII: los acentos van como \uXXXX.
fn ascii(v: &Value) -> String {
    v.to_string().chars().map(|c| {
        if c.is_ascii() { c.to_string() } else {
            let mut b = [0u16; 2];
            c.encode_utf16(&mut b).iter().map(|u| format!("\\u{u:04x}")).collect()
        }
    }).collect()
}

fn mensaje(r: &Respuesta) -> String {
    let j = r.json();
    ["error_summary", "error_description", "error"].iter().find_map(|c| j[*c].as_str().map(String::from))
        .unwrap_or_else(|| format!("HTTP {} {}", r.estado, r.texto.chars().take(200).collect::<String>()))
}

fn exigir(r: Respuesta) -> R<Value> {
    if r.estado == 200 {
        return Ok(r.json());
    }
    let m = mensaje(&r);
    if m.contains("insufficient_space") {
        return error("no queda espacio en Dropbox");
    }
    error(format!("Dropbox: {m}"))
}

impl Nube for Dropbox {
    fn cuenta(&self, p: &Progreso) -> R<DatosCuenta> {
        let c = exigir(self.api("users/get_current_account", "null", p)?)?;
        let u = exigir(self.api("users/get_space_usage", "null", p)?)?;
        Ok(DatosCuenta {
            titular: c["email"].as_str().or(c["name"]["display_name"].as_str()).unwrap_or("").into(),
            usado: u["used"].as_u64().unwrap_or(0),
            total: u["allocation"]["allocated"].as_u64(),
        })
    }

    fn subir(&self, s: &Subida) -> R<String> {
        let total = s.huellas.tamano;
        let mut ruta = partes_carpeta(s.carpeta);
        ruta.push(s.nombre.into());
        let commit = json!({"path": format!("/{}", ruta.join("/")), "mode": "overwrite", "autorename": false, "mute": true});
        let meta = if total <= PARTE {
            exigir(self.contenido("files/upload", &commit, s, 0, total)?)?
        } else {
            let r = self.contenido("files/upload_session/start", &json!({"close": false}), s, 0, PARTE)?;
            let sesion = exigir(r)?["session_id"].as_str().unwrap_or("").to_string();
            let mut pos = PARTE;
            let mut correcciones = 0;
            loop {
                let n = PARTE.min(total - pos);
                let fin = pos + n >= total;
                let cursor = json!({"session_id": sesion, "offset": pos});
                let r = if fin {
                    self.contenido("files/upload_session/finish", &json!({"cursor": cursor, "commit": commit}), s, pos, n)?
                } else {
                    self.contenido("files/upload_session/append_v2", &json!({"cursor": cursor, "close": false}), s, pos, n)?
                };
                // Si se perdió una respuesta, Dropbox puede tener más datos de los que creemos.
                let e = r.json();
                let correcta = [&e["error"]["correct_offset"], &e["error"]["lookup_failed"]["correct_offset"]]
                    .iter().find_map(|v| v.as_u64());
                if let (409, Some(c)) = (r.estado, correcta) {
                    correcciones += 1;
                    if correcciones > 10 || c > total {
                        return error("Dropbox no acepta la posición de la subida");
                    }
                    pos = c;
                    continue;
                }
                let v = exigir(r)?;
                if fin {
                    break v;
                }
                pos += n;
            }
        };
        if meta["size"].as_u64() != Some(total) || meta["content_hash"].as_str() != Some(&s.huellas.dropbox) {
            return error("la copia en Dropbox no es igual a la original");
        }
        Ok(meta["path_display"].as_str().or(commit["path"].as_str()).unwrap_or("").into())
    }

    fn borrar(&self, id: &str, p: &Progreso) -> R<()> {
        let r = self.api("files/delete_v2", &json!({ "path": id }).to_string(), p)?;
        if r.estado == 409 && r.texto.contains("not_found") {
            return Ok(());
        }
        exigir(r).map(|_| ())
    }
}
