use super::{Espacio, Instantanea};
use crate::error::{error, R};
use crate::modelo::Volumen;
use crate::progreso::Progreso;
use base64::prelude::*;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::Mutex;

/// Discos simulados para las pruebas: (raíz, volumen).
pub static DISCOS: Mutex<Vec<(String, Volumen)>> = Mutex::new(Vec::new());

pub fn volumen(ruta: &str) -> Option<Volumen> {
    DISCOS.lock().unwrap().iter().find(|d| ruta.starts_with(&d.0)).map(|d| d.1.clone())
}

pub fn raiz_de_serie(serie: u32) -> Option<String> {
    DISCOS.lock().unwrap().iter().find(|d| d.1.serie == serie).map(|d| d.0.clone())
}

pub fn espacio(_: &Path) -> Option<Espacio> {
    None
}

pub fn huella_desde_disco(ruta: &Path, progreso: &Progreso) -> R<String> {
    crate::destino::huella_simple(ruta, progreso)
}

pub fn preparar_proceso() {}

pub fn sin_ventana(_: &mut std::process::Command) {}

pub fn proteger(texto: &str) -> R<String> {
    Ok(BASE64_STANDARD.encode(texto))
}

pub fn desproteger(sellado: &str) -> R<String> {
    match BASE64_STANDARD.decode(sellado).ok().and_then(|b| String::from_utf8(b).ok()) {
        Some(t) => Ok(t),
        None => error("secreto dañado"),
    }
}

pub struct ConexionRed;

pub fn conectar_red(_: &str, _: &str, _: &str) -> R<ConexionRed> {
    Ok(ConexionRed)
}

pub fn ruta_real(ruta: &str) -> String {
    ruta.into()
}

pub fn instantanea(_: &Path) -> R<Instantanea> {
    error("las instantáneas solo existen en Windows")
}

pub fn permitir_usuario(_: &str) -> R<String> {
    error("solo en Windows")
}

fn zocalo() -> std::path::PathBuf {
    super::carpeta_datos().join("caronte.sock")
}

pub fn servir(_permitidos: &[String], atender: impl Fn(&str) -> String + Send + Sync + 'static) -> R<()> {
    let ruta = zocalo();
    let _ = std::fs::remove_file(&ruta);
    let oyente = UnixListener::bind(&ruta)?;
    let atender = std::sync::Arc::new(atender);
    std::thread::spawn(move || {
        for c in oyente.incoming().flatten() {
            let atender = atender.clone();
            std::thread::spawn(move || {
                let mut linea = String::new();
                if BufReader::new(&c).read_line(&mut linea).is_ok() {
                    let mut c = &c;
                    let _ = c.write_all((atender(&linea) + "\n").as_bytes());
                }
            });
        }
    });
    Ok(())
}

pub fn pedir(peticion: &str) -> std::io::Result<String> {
    let mut c = UnixStream::connect(zocalo())?;
    c.write_all(peticion.as_bytes())?;
    c.write_all(b"\n")?;
    let mut linea = String::new();
    BufReader::new(c).read_line(&mut linea)?;
    Ok(linea)
}
