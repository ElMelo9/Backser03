//! Avance de la copia en curso, y la forma de detenerla.

use crate::error::{Detenido, Fallo, R};
use serde::{Deserialize, Serialize};
use std::io::{self, Read};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct EnCurso {
    pub tarea: String,
    pub nombre: String,
    pub origen: String,
    pub destinos: String,
    /// "Comprimiendo", "Comprobando", "Copiando a Disco A", ...
    pub fase: String,
    pub hecho: u64,
    pub total: u64,
    /// Bytes por segundo.
    pub velocidad: u64,
    /// Porcentaje de toda la tarea, 0 a 100.
    pub porcentaje: f32,
    pub inicio: String,
}

struct Interno {
    datos: EnCurso,
    tramo: (f32, f32),
    muestras: Vec<(Instant, u64)>,
}

#[derive(Clone)]
pub struct Progreso {
    interno: Arc<Mutex<Interno>>,
    detener: Arc<AtomicBool>,
}

impl Progreso {
    pub fn nuevo(datos: EnCurso, detener: Arc<AtomicBool>) -> Self {
        Progreso {
            interno: Arc::new(Mutex::new(Interno { datos, tramo: (0.0, 0.0), muestras: vec![] })),
            detener,
        }
    }

    pub fn de_prueba() -> Self {
        Self::nuevo(EnCurso::default(), Arc::default())
    }

    pub fn ver(&self) -> EnCurso {
        self.interno.lock().unwrap().datos.clone()
    }

    /// Empieza una fase que ocupa de `desde` a `hasta` (0 a 100) del total de la tarea.
    pub fn fase(&self, nombre: &str, total: u64, desde: f32, hasta: f32) {
        let mut i = self.interno.lock().unwrap();
        i.datos.fase = nombre.into();
        i.datos.hecho = 0;
        i.datos.total = total;
        i.datos.velocidad = 0;
        i.datos.porcentaje = desde;
        i.tramo = (desde, hasta);
        i.muestras = vec![(Instant::now(), 0)];
    }

    pub fn poner(&self, hecho: u64) {
        let mut i = self.interno.lock().unwrap();
        i.datos.hecho = hecho.min(i.datos.total.max(hecho));
        let ahora = Instant::now();
        // Velocidad de los últimos 10 s; una reanudación puede retroceder el contador.
        if i.muestras.last().is_none_or(|u| ahora - u.0 > Duration::from_millis(250) || hecho < u.1) {
            if i.muestras.last().is_some_and(|u| hecho < u.1) {
                i.muestras.clear();
            }
            i.muestras.push((ahora, hecho));
            i.muestras.retain(|m| ahora - m.0 < Duration::from_secs(10));
            let (t0, h0) = i.muestras[0];
            let segundos = (ahora - t0).as_secs_f64();
            if segundos > 0.5 {
                i.datos.velocidad = ((hecho - h0) as f64 / segundos) as u64;
            }
        }
        let (a, b) = i.tramo;
        let parte = if i.datos.total == 0 { 1.0 } else { (hecho as f64 / i.datos.total as f64).min(1.0) as f32 };
        i.datos.porcentaje = a + (b - a) * parte;
    }

    pub fn sumar(&self, n: u64) {
        let hecho = self.interno.lock().unwrap().datos.hecho + n;
        self.poner(hecho);
    }

    pub fn comprobar(&self) -> R<()> {
        if self.detener.load(Ordering::Relaxed) { Err(Fallo::Detenido) } else { Ok(()) }
    }

    /// Espera sin dejar de atender la orden de detener.
    pub fn dormir(&self, segundos: u64) -> R<()> {
        let fin = Instant::now() + Duration::from_secs(segundos);
        while Instant::now() < fin {
            self.comprobar()?;
            std::thread::sleep(Duration::from_millis(200).min(fin - Instant::now()));
        }
        self.comprobar()
    }

    /// Lector que cuenta lo leído y se corta si se pide detener.
    pub fn leer<L: Read>(&self, lector: L) -> Contador<'_, L> {
        Contador { lector, progreso: self }
    }
}

pub struct Contador<'a, L> {
    lector: L,
    progreso: &'a Progreso,
}

impl<L: Read> Read for Contador<'_, L> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        if self.progreso.comprobar().is_err() {
            return Err(io::Error::other(Detenido));
        }
        let n = self.lector.read(b)?;
        self.progreso.sumar(n as u64);
        Ok(n)
    }
}
