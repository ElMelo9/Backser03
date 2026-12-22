//! Subida directa a Dropbox y Google Drive.

mod drive;
mod dropbox;

pub use drive::Drive;
pub use dropbox::Dropbox;

use crate::destino::Huellas;
use crate::error::{error, Fallo, R};
use crate::modelo::{Cuenta, Servicio};
use crate::progreso::Progreso;
use serde_json::Value;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, RwLock};
use std::time::{Duration, Instant};
use ureq::tls::{RootCerts, TlsConfig};
use ureq::{Agent, SendBody};

/// Tamaño de cada parte. Debe ser múltiplo de 4 MB (Dropbox) y de 256 KB (Google).
pub const PARTE: u64 = 16 << 20;
const REINTENTOS: u32 = 8;
/// En las pruebas no se espera de verdad entre reintentos.
pub static PRISA: AtomicBool = AtomicBool::new(false);

/// Direcciones de los servicios. Solo las pruebas las cambian.
#[derive(Clone)]
pub struct Direcciones {
    pub dropbox_web: String,
    pub dropbox_api: String,
    pub dropbox_contenido: String,
    pub google_oauth: String,
    pub google_api: String,
    pub telegram: String,
}

static DIRECCIONES: RwLock<Option<Direcciones>> = RwLock::new(None);

pub fn direcciones() -> Direcciones {
    DIRECCIONES.read().unwrap().clone().unwrap_or_else(|| Direcciones {
        dropbox_web: "https://www.dropbox.com".into(),
        dropbox_api: "https://api.dropboxapi.com".into(),
        dropbox_contenido: "https://content.dropboxapi.com".into(),
        google_oauth: "https://oauth2.googleapis.com".into(),
        google_api: "https://www.googleapis.com".into(),
        telegram: "https://api.telegram.org".into(),
    })
}

/// Para pruebas: todo a un servidor local.
pub fn usar_servidor(base: &str) {
    let b = base.to_string();
    *DIRECCIONES.write().unwrap() = Some(Direcciones {
        dropbox_web: b.clone(), dropbox_api: b.clone(), dropbox_contenido: b.clone(), google_oauth: b.clone(),
        google_api: b.clone(), telegram: b,
    });
}

pub struct Respuesta {
    pub estado: u16,
    pub cabeceras: ureq::http::HeaderMap,
    pub texto: String,
}

impl Respuesta {
    pub fn json(&self) -> Value {
        serde_json::from_str(&self.texto).unwrap_or(Value::Null)
    }

    pub fn cabecera(&self, n: &str) -> Option<&str> {
        self.cabeceras.get(n).and_then(|v| v.to_str().ok())
    }
}

pub struct Http {
    agente: Agent,
}

impl Default for Http {
    fn default() -> Self {
        let agente = Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .timeout_connect(Some(Duration::from_secs(30)))
            .timeout_send_body(Some(Duration::from_secs(1800)))
            .timeout_recv_response(Some(Duration::from_secs(180)))
            .timeout_recv_body(Some(Duration::from_secs(180)))
            .user_agent(concat!("CaronteSync/", env!("CARGO_PKG_VERSION")))
            // Los certificados de Windows: respeta los que instale la empresa.
            .tls_config(TlsConfig::builder().root_certs(RootCerts::PlatformVerifier).build())
            .build()
            .into();
        Http { agente }
    }
}

impl Http {
    pub fn pedir<'b>(&self, metodo: &str, url: &str, cabeceras: &[(&str, &str)], cuerpo: Cuerpo<'b>) -> R<Respuesta> {
        let mut parte: Box<dyn Read + 'b>;     // antes que la petición, que la toma prestada
        let mut p = ureq::http::Request::builder().method(metodo).uri(url);
        for (n, v) in cabeceras {
            p = p.header(*n, *v);
        }
        let (x, n): (Box<dyn Read + 'b>, u64) = match cuerpo {
            Cuerpo::Nada => (Box::new(io::empty()), 0),
            Cuerpo::Texto(t) => (Box::new(t.as_bytes()), t.len() as u64),
            Cuerpo::Parte(x, n) => (x, n),
        };
        parte = x;
        let largo = n;
        let mal = |e| Fallo::Definitivo(format!("petición no válida: {e}"));
        let servidor = url.split('/').nth(2).unwrap_or("").to_string();
        let r = if matches!(metodo, "GET" | "DELETE") {
            self.agente.run(p.body(()).map_err(mal)?)
        } else {
            self.agente.run(p.header("Content-Length", largo.to_string()).body(SendBody::from_reader(&mut parte)).map_err(mal)?)
        };
        let mut r = r.map_err(|e| de_red(e, &servidor))?;
        let texto = r.body_mut().with_config().limit(20 << 20).lossy_utf8(true).read_to_string().map_err(|e| de_red(e, &servidor))?;
        Ok(Respuesta { estado: r.status().as_u16(), cabeceras: r.headers().clone(), texto })
    }

    pub fn formulario(&self, url: &str, campos: &[(&str, &str)]) -> R<Respuesta> {
        let t = campos.iter().map(|(k, v)| format!("{k}={}", codificar(v))).collect::<Vec<_>>().join("&");
        self.pedir("POST", url, &[("Content-Type", "application/x-www-form-urlencoded")], Cuerpo::Texto(&t))
    }
}

pub enum Cuerpo<'a> {
    Nada,
    Texto(&'a str),
    Parte(Box<dyn Read + 'a>, u64),
}

fn de_red(e: ureq::Error, servidor: &str) -> Fallo {
    if let ureq::Error::Io(x) = &e {
        if x.get_ref().is_some_and(|i| i.is::<crate::error::Detenido>()) {
            return Fallo::Detenido;
        }
    }
    let m = match &e {
        ureq::Error::HostNotFound => format!("no se encuentra {servidor}; revise la conexión a internet"),
        ureq::Error::Timeout(_) => format!("{servidor} no responde"),
        otro => format!("error de red con {servidor} ({otro})"),
    };
    Fallo::Temporal { mensaje: m, espera: None }
}

pub fn codificar(s: &str) -> String {
    s.bytes().map(|b| match b {
        b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
        _ => format!("%{b:02X}"),
    }).collect()
}

/// Reintenta los fallos temporales con esperas crecientes (hasta unos 8 minutos en total).
pub fn reintentar<T>(progreso: &Progreso, mut f: impl FnMut() -> R<T>) -> R<T> {
    let mut intento = 0;
    loop {
        match f() {
            Err(Fallo::Temporal { mensaje, espera }) => {
                intento += 1;
                if intento > REINTENTOS {
                    return Err(Fallo::Temporal { mensaje, espera });
                }
                let s = espera.unwrap_or(1 << intento.min(7)).min(300);
                log::warn!("{mensaje}. Reintento {intento} de {REINTENTOS} en {s} s.");
                progreso.dormir(if PRISA.load(Relaxed) { 0 } else { s })?;
            }
            otro => return otro,
        }
    }
}

/// Errores comunes: 429 y 5xx son temporales.
fn revisar(r: &Respuesta, servicio: &str) -> R<()> {
    if r.estado == 429 || r.estado == 408 || r.estado >= 500 {
        return Err(Fallo::Temporal {
            mensaje: format!("{servicio} respondió HTTP {}", r.estado),
            espera: r.cabecera("retry-after").and_then(|v| v.parse().ok()),
        });
    }
    Ok(())
}

/// Reparte el ancho de banda: `None` = sin límite.
pub struct Limite(Option<Mutex<(Instant, f64)>>, f64);

impl Limite {
    pub fn nuevo(mbps: Option<u32>) -> Self {
        let por_segundo = mbps.unwrap_or(0) as f64 * 1_000_000.0 / 8.0;
        Limite((por_segundo > 0.0).then(|| Mutex::new((Instant::now(), 0.0))), por_segundo)
    }

    fn gastar(&self, n: usize) {
        let Some(m) = &self.0 else { return };
        let espera = {
            let mut g = m.lock().unwrap();
            let pasado = g.0.elapsed().as_secs_f64();
            // Lo no usado no se acumula más de un segundo.
            g.1 = (g.1 - pasado * self.1).max(-self.1) + n as f64;
            g.0 = Instant::now();
            g.1 / self.1
        };
        if espera > 0.0 {
            std::thread::sleep(Duration::from_secs_f64(espera.min(5.0)));
        }
    }
}

struct Frenado<'a, L>(L, &'a Limite);

impl<L: Read> Read for Frenado<'_, L> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        let tope = b.len().min(1 << 16);
        let n = self.0.read(&mut b[..tope])?;
        self.1.gastar(n);
        Ok(n)
    }
}

/// Una parte del archivo, contando el avance desde `desde`.
fn parte<'a>(ruta: &Path, desde: u64, largo: u64, progreso: &'a Progreso, limite: &'a Limite) -> R<Cuerpo<'a>> {
    let mut f = File::open(ruta)?;
    f.seek(SeekFrom::Start(desde))?;
    progreso.poner(desde);
    Ok(Cuerpo::Parte(Box::new(progreso.leer(Frenado(io::BufReader::new(f).take(largo), limite))), largo))
}

pub struct Subida<'a> {
    pub ruta: &'a Path,
    pub huellas: &'a Huellas,
    pub carpeta: &'a str,
    pub nombre: &'a str,
    pub progreso: &'a Progreso,
    pub limite: &'a Limite,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct DatosCuenta {
    pub titular: String,
    pub usado: u64,
    pub total: Option<u64>,
}

pub trait Nube {
    fn cuenta(&self, progreso: &Progreso) -> R<DatosCuenta>;
    /// Sube y comprueba. Devuelve el identificador para borrarla después.
    fn subir(&self, s: &Subida) -> R<String>;
    fn borrar(&self, id: &str, progreso: &Progreso) -> R<()>;
}

pub fn conectar(c: &Cuenta) -> R<Box<dyn Nube>> {
    if c.permiso.is_empty() {
        return error(format!("la cuenta de {} no está vinculada; vincúlela en Ajustes", c.servicio.nombre()));
    }
    Ok(match c.servicio {
        Servicio::Dropbox => Box::new(Dropbox::nuevo(c)),
        Servicio::GoogleDrive => Box::new(Drive::nuevo(c)),
    })
}

fn partes_carpeta(carpeta: &str) -> Vec<String> {
    carpeta.split(['/', '\\']).map(str::trim).filter(|p| !p.is_empty()).map(String::from).collect()
}
