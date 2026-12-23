//! Lee y comprime varios archivos a la vez.
//!
//! Abrir un archivo en Windows puede tardar 100 ms si lo revisa un antivirus o si el disco es
//! lento. De a uno, 3000 archivos pequeños son cinco minutos de espera. Aquí varios hilos los
//! abren y comprimen por adelantado, y quien arma la copia los recibe en orden.

use crate::comprimir::{abrir, fecha_para_anotar, leer_y_escribir, opciones, Ficha, Leido};
use crate::error::{Fallo, R};
use crate::escaneo::Entrada;
use crate::progreso::Progreso;
use std::collections::HashMap;
use std::io::Cursor;
use std::sync::{Condvar, Mutex};
use zip::ZipWriter;

/// Los más grandes se leen aparte, de a uno, sin cargarlos en memoria.
pub const PEQUENO: u64 = 8 << 20;
/// Lo que limita es la espera, no el procesador: conviene tener más hilos que núcleos.
const HILOS: usize = 12;
/// Cuánto se puede adelantar a quien arma la copia. Acota la memoria (256 MB en el peor caso).
const VENTANA: usize = 32;

pub enum Hecho {
    /// Un ZIP en memoria con ese único archivo, ya comprimido y cifrado.
    Listo { zip: Vec<u8>, ficha: Ficha, aviso: Option<String> },
    Ocupado,
    /// No se pudo leer; el texto dice por qué.
    Aviso(String),
    Fallo(Fallo),
}

#[derive(Default)]
struct Interno {
    siguiente: usize,
    recogidos: usize,
    hechos: HashMap<usize, Hecho>,
    cerrar: bool,
}

pub struct Adelanto<'a> {
    archivos: Vec<&'a Entrada>,
    interno: Mutex<Interno>,
    cambio: Condvar,
    clave: &'a str,
    progreso: &'a Progreso,
}

/// Al terminar, bien o mal, los hilos dejan de trabajar.
pub struct Cierre<'a, 'b>(&'b Adelanto<'a>);

impl Drop for Cierre<'_, '_> {
    fn drop(&mut self) {
        self.0.interno.lock().unwrap_or_else(|e| e.into_inner()).cerrar = true;
        self.0.cambio.notify_all();
    }
}

impl<'a> Adelanto<'a> {
    pub fn nuevo(archivos: Vec<&'a Entrada>, clave: &'a str, progreso: &'a Progreso) -> Self {
        Adelanto { archivos, interno: Mutex::default(), cambio: Condvar::new(), clave, progreso }
    }

    pub fn empezar<'s, 'b: 's>(&'b self, s: &'s std::thread::Scope<'s, '_>) -> Cierre<'a, 'b> {
        for _ in 0..HILOS.min(self.archivos.len()) {
            s.spawn(|| self.trabajar());
        }
        Cierre(self)
    }

    fn trabajar(&self) {
        loop {
            let i = {
                let mut g = self.interno.lock().unwrap();
                loop {
                    if g.cerrar || g.siguiente >= self.archivos.len() {
                        return;
                    }
                    if g.siguiente < g.recogidos + VENTANA {
                        break;
                    }
                    g = self.cambio.wait(g).unwrap();
                }
                g.siguiente += 1;
                g.siguiente - 1
            };
            let h = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.hacer(self.archivos[i])))
                .unwrap_or_else(|_| Hecho::Fallo(Fallo::Definitivo("error interno al comprimir; vea el registro".into())));
            self.interno.lock().unwrap().hechos.insert(i, h);
            self.cambio.notify_all();
        }
    }

    fn hacer(&self, e: &Entrada) -> Hecho {
        let f = match abrir(&e.ruta) {
            Ok(f) => f,
            Err(x) if crate::comprimir::en_uso(&x) => return Hecho::Ocupado,
            Err(x) => {
                self.progreso.sumar(e.tamano);
                return Hecho::Aviso(format!("{}: {x}", e.rel));
            }
        };
        let r = (|| -> R<Hecho> {
            let mut zip = ZipWriter::new(Cursor::new(Vec::with_capacity(e.tamano as usize / 2 + 256)));
            zip.start_file(e.rel.as_str(), opciones(&e.rel, e.tamano, e.modificado, self.clave))?;
            Ok(match leer_y_escribir(&f, e, &mut zip, self.progreso)? {
                Leido::Error(x) => Hecho::Aviso(format!("{}: {x}", e.rel)),
                Leido::Bien { tamano, huella, cambio } => {
                    let (modificado, aviso) = fecha_para_anotar(e, cambio);
                    Hecho::Listo { zip: zip.finish()?.into_inner(), ficha: Ficha { tamano, modificado, huella }, aviso }
                }
            })
        })();
        r.unwrap_or_else(Hecho::Fallo)
    }

    /// El archivo número `i` de la lista. Hay que pedirlos en orden.
    pub fn recoger(&self, i: usize) -> R<Hecho> {
        let mut g = self.interno.lock().unwrap();
        loop {
            if let Some(h) = g.hechos.remove(&i) {
                g.recogidos = i + 1;
                self.cambio.notify_all();
                return match h {
                    Hecho::Fallo(f) => Err(f),
                    h => Ok(h),
                };
            }
            g = self.cambio.wait(g).unwrap();
        }
    }
}
