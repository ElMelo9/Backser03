use super::*;
use serde_json::json;

/// Solo da acceso a los archivos que crea este programa.
const ALCANCE: &str = "https://www.googleapis.com/auth/drive.file";
const CARPETA: &str = "application/vnd.google-apps.folder";
const CAMPOS: &str = "id,name,size,md5Checksum";

pub struct Drive {
    http: Http,
    app: String,
    secreto: String,
    permiso: String,
    acceso: Mutex<Option<String>>,
}

pub struct VinculoGoogle {
    pub codigo: String,
    pub direccion: String,
    pub dispositivo: String,
    pub intervalo: u64,
}

impl Drive {
    pub fn nuevo(c: &Cuenta) -> Self {
        Drive { http: Http::default(), app: c.app_id.clone(), secreto: c.app_secreto.clone(),
                permiso: c.permiso.clone(), acceso: Mutex::new(None) }
    }

    pub fn iniciar_vinculo(app: &str) -> R<VinculoGoogle> {
        let r = Http::default().formulario(&format!("{}/device/code", direcciones().google_oauth),
                                           &[("client_id", app.trim()), ("scope", ALCANCE)])?;
        let j = r.json();
        match (j["device_code"].as_str(), j["user_code"].as_str()) {
            (Some(d), Some(c)) if r.estado == 200 => Ok(VinculoGoogle {
                codigo: c.into(),
                direccion: j["verification_url"].as_str().or(j["verification_uri"].as_str())
                    .unwrap_or("https://www.google.com/device").into(),
                dispositivo: d.into(),
                intervalo: j["interval"].as_u64().unwrap_or(5),
            }),
            _ => error(format!("Google rechazó la solicitud ({}). Compruebe que el ID de cliente sea del tipo «TVs y dispositivos de entrada limitada» y que la API de Google Drive esté habilitada", mensaje(&r))),
        }
    }

    /// None = el usuario todavía no aceptó.
    pub fn completar_vinculo(app: &str, secreto: &str, dispositivo: &str) -> R<Option<String>> {
        let r = Http::default().formulario(&format!("{}/token", direcciones().google_oauth), &[
            ("client_id", app.trim()), ("client_secret", secreto.trim()), ("device_code", dispositivo),
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code")])?;
        let j = r.json();
        if let (200, Some(t)) = (r.estado, j["refresh_token"].as_str()) {
            return Ok(Some(t.into()));
        }
        match j["error"].as_str() {
            Some("authorization_pending") | Some("slow_down") => Ok(None),
            Some("access_denied") => error("Se rechazó el permiso en la cuenta de Google"),
            Some("expired_token") => error("El código venció. Vuelva a empezar"),
            _ => error(format!("Google no completó la vinculación: {}", mensaje(&r))),
        }
    }

    fn acceso(&self) -> R<String> {
        if let Some(a) = self.acceso.lock().unwrap().clone() {
            return Ok(a);
        }
        let r = self.http.formulario(&format!("{}/token", direcciones().google_oauth), &[
            ("grant_type", "refresh_token"), ("refresh_token", &self.permiso), ("client_id", &self.app), ("client_secret", &self.secreto)])?;
        revisar(&r, "Google")?;
        match r.json()["access_token"].as_str() {
            Some(t) if r.estado == 200 => {
                *self.acceso.lock().unwrap() = Some(t.into());
                Ok(t.into())
            }
            _ => error(format!("Google ya no acepta el permiso ({}). Vuelva a vincular la cuenta en Ajustes", mensaje(&r))),
        }
    }

    fn llamar(&self, metodo: &str, url: &str, extra: &[(&str, &str)], cuerpo: &str) -> R<Respuesta> {
        for vuelta in 0..2 {
            let auto = format!("Bearer {}", self.acceso()?);
            let mut cab = vec![("Authorization", auto.as_str())];
            if !cuerpo.is_empty() {
                cab.push(("Content-Type", "application/json; charset=UTF-8"));
            }
            cab.extend_from_slice(extra);
            let r = self.http.pedir(metodo, url, &cab, if cuerpo.is_empty() { Cuerpo::Nada } else { Cuerpo::Texto(cuerpo) })?;
            if r.estado == 401 && vuelta == 0 {
                *self.acceso.lock().unwrap() = None;
                continue;
            }
            revisar_google(&r)?;
            return Ok(r);
        }
        unreachable!()
    }

    fn api(&self, metodo: &str, ruta: &str, cuerpo: &str, p: &Progreso) -> R<Respuesta> {
        let url = format!("{}/drive/v3/{ruta}", direcciones().google_api);
        reintentar(p, || self.llamar(metodo, &url, &[], cuerpo))
    }

    fn buscar(&self, nombre: &str, padre: &str, carpeta: bool, p: &Progreso) -> R<Option<String>> {
        let q = format!("name = '{}' and '{padre}' in parents and trashed = false and mimeType {} '{CARPETA}'",
                        nombre.replace('\\', "\\\\").replace('\'', "\\'"), if carpeta { "=" } else { "!=" });
        let r = exigir(self.api("GET", &format!("files?q={}&fields=files(id,name)&spaces=drive&pageSize=10", codificar(&q)), "", p)?)?;
        Ok(r["files"][0]["id"].as_str().map(String::from))
    }

    fn carpeta(&self, carpeta: &str, p: &Progreso) -> R<String> {
        let mut padre = "root".to_string();
        for parte in partes_carpeta(carpeta) {
            padre = match self.buscar(&parte, &padre, true, p)? {
                Some(id) => id,
                None => {
                    let m = json!({"name": parte, "mimeType": CARPETA, "parents": [padre]}).to_string();
                    exigir(self.api("POST", "files?fields=id", &m, p)?)?["id"].as_str().unwrap_or("").into()
                }
            };
        }
        Ok(padre)
    }
}

fn revisar_google(r: &Respuesta) -> R<()> {
    revisar(r, "Google Drive")?;
    if r.estado == 403 {
        let razon = r.json()["error"]["errors"][0]["reason"].as_str().unwrap_or("").to_string();
        if ["rateLimitExceeded", "userRateLimitExceeded", "backendError", "internalError"].contains(&razon.as_str()) {
            return Err(Fallo::Temporal { mensaje: "límite de uso de Google Drive".into(), espera: None });
        }
    }
    Ok(())
}

fn mensaje(r: &Respuesta) -> String {
    let j = r.json();
    j["error"]["message"].as_str().or(j["error_description"].as_str()).or(j["error"].as_str()).map(String::from)
        .unwrap_or_else(|| format!("HTTP {}", r.estado))
}

fn exigir(r: Respuesta) -> R<Value> {
    if (200..300).contains(&r.estado) {
        return Ok(r.json());
    }
    if r.texto.contains("storageQuotaExceeded") {
        return error("no queda espacio en Google Drive");
    }
    error(format!("Google Drive: {}", mensaje(&r)))
}

impl Nube for Drive {
    fn cuenta(&self, p: &Progreso) -> R<DatosCuenta> {
        let j = exigir(self.api("GET", "about?fields=user(displayName,emailAddress),storageQuota(limit,usage)", "", p)?)?;
        let n = |v: &Value| v.as_str().and_then(|s| s.parse().ok()).or(v.as_u64());
        Ok(DatosCuenta {
            titular: j["user"]["emailAddress"].as_str().or(j["user"]["displayName"].as_str()).unwrap_or("").into(),
            usado: n(&j["storageQuota"]["usage"]).unwrap_or(0),
            total: n(&j["storageQuota"]["limit"]),
        })
    }

    fn subir(&self, s: &Subida) -> R<String> {
        let total = s.huellas.tamano;
        let padre = self.carpeta(s.carpeta, s.progreso)?;
        // La sesión de subida pertenece a un archivo; si algo falla antes de terminar, no queda nada.
        let (metodo, ruta, meta) = match self.buscar(s.nombre, &padre, false, s.progreso)? {
            Some(id) => ("PATCH", format!("files/{id}"), json!({})),
            None => ("POST", "files".to_string(), json!({"name": s.nombre, "parents": [padre]})),
        };
        let url = format!("{}/upload/drive/v3/{ruta}?uploadType=resumable&fields={}", direcciones().google_api, codificar(CAMPOS));
        let largo = total.to_string();
        let r = reintentar(s.progreso, || self.llamar(metodo, &url,
            &[("X-Upload-Content-Type", "application/octet-stream"), ("X-Upload-Content-Length", &largo)], &meta.to_string()))?;
        let sesion = r.cabecera("location").map(String::from);
        exigir(r)?;
        let Some(sesion) = sesion else { return error("Google Drive no devolvió la dirección de la subida") };

        let mut pos = 0;
        let mut fallos = 0;
        let mut sin_avance = 0;
        let meta = loop {
            // Tras un fallo se pregunta cuánto recibió y se sigue desde ahí.
            let intento = (|| {
                let r = if fallos > 0 {
                    self.http.pedir("PUT", &sesion, &[("Content-Range", &format!("bytes */{total}"))], Cuerpo::Nada)?
                } else {
                    let n = PARTE.min(total - pos);
                    let rango = if n > 0 { format!("bytes {pos}-{}/{total}", pos + n - 1) } else { format!("bytes */{total}") };
                    self.http.pedir("PUT", &sesion, &[("Content-Range", &rango)], parte(s.ruta, pos, n, s.progreso, s.limite)?)?
                };
                revisar_google(&r)?;
                Ok(r)
            })();
            let r = match intento {
                Ok(r) => r,
                Err(Fallo::Temporal { mensaje, espera }) => {
                    fallos += 1;
                    if fallos > REINTENTOS {
                        return Err(Fallo::Temporal { mensaje, espera });
                    }
                    log::warn!("{mensaje}. Reintento {fallos} de {REINTENTOS}.");
                    s.progreso.dormir(if PRISA.load(Relaxed) { 0 } else { espera.unwrap_or(1 << fallos.min(7)).min(300) })?;
                    continue;
                }
                Err(e) => return Err(e),
            };
            fallos = 0;
            match r.estado {
                200 | 201 => break r.json(),
                308 => {
                    let recibido = r.cabecera("range").and_then(|v| v.rsplit('-').next()?.parse::<u64>().ok()).map_or(0, |x| x + 1);
                    sin_avance = if recibido <= pos { sin_avance + 1 } else { 0 };
                    if sin_avance > REINTENTOS || recibido > total {
                        return error("Google Drive no está aceptando los datos");
                    }
                    pos = recibido;
                }
                404 | 410 => return Err(Fallo::Temporal { mensaje: "la subida a Google Drive venció".into(), espera: None }),
                _ => return exigir(r).map(|_| String::new()),
            }
        };
        let id = meta["id"].as_str().unwrap_or("").to_string();
        let meta = if meta["md5Checksum"].is_string() { meta } else {
            exigir(self.api("GET", &format!("files/{id}?fields={}", codificar(CAMPOS)), "", s.progreso)?)?
        };
        let tamano = meta["size"].as_str().and_then(|x| x.parse::<u64>().ok()).or(meta["size"].as_u64());
        if tamano != Some(total) || meta["md5Checksum"].as_str() != Some(&s.huellas.md5) {
            return error("la copia en Google Drive no es igual a la original");
        }
        Ok(id)
    }

    fn borrar(&self, id: &str, p: &Progreso) -> R<()> {
        let r = self.api("DELETE", &format!("files/{}", codificar(id)), "", p)?;
        if r.estado == 404 { Ok(()) } else { exigir(r).map(|_| ()) }
    }
}
