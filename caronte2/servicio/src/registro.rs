//! Registro en un archivo, con dos anteriores de reserva.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const TOPE: u64 = 5 << 20;

struct Registro {
    ruta: PathBuf,
    archivo: Mutex<Option<File>>,
    consola: bool,
}

pub fn iniciar(carpeta: &Path, consola: bool) {
    let r = Registro { ruta: carpeta.join("registro.log"), archivo: Mutex::new(None), consola };
    if log::set_boxed_logger(Box::new(r)).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
    std::panic::set_hook(Box::new(|p| log::error!("Error interno: {p}")));
}

impl log::Log for Registro {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::Level::Info && (m.target().starts_with("nucleo") || m.target().starts_with("caronte"))
    }

    fn log(&self, r: &log::Record) {
        if !self.enabled(r.metadata()) {
            return;
        }
        let nivel = match r.level() {
            log::Level::Error => "ERROR",
            log::Level::Warn => "AVISO",
            _ => "INFO ",
        };
        let linea = format!("{} {nivel} {}\r\n", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"), r.args());
        if self.consola {
            print!("{linea}");
        }
        let mut g = self.archivo.lock().unwrap_or_else(|e| e.into_inner());
        if g.as_ref().and_then(|f| f.metadata().ok()).is_some_and(|m| m.len() > TOPE) {
            *g = None;
            let _ = std::fs::rename(self.ruta.with_extension("1.log"), self.ruta.with_extension("2.log"));
            let _ = std::fs::rename(&self.ruta, self.ruta.with_extension("1.log"));
        }
        if g.is_none() {
            *g = OpenOptions::new().create(true).append(true).open(&self.ruta).ok();
        }
        if let Some(f) = g.as_mut() {
            let _ = f.write_all(linea.as_bytes());
        }
    }

    fn flush(&self) {}
}
