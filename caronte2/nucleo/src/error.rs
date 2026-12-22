//! Errores con mensajes en español, listos para mostrar.

use std::fmt;
use std::io;

#[derive(Debug, Clone, PartialEq)]
pub enum Fallo {
    /// El usuario (o el apagado del equipo) detuvo la copia.
    Detenido,
    /// Puede funcionar si se reintenta: cortes de red, límites de uso.
    Temporal { mensaje: String, espera: Option<u64> },
    /// No tiene sentido reintentar sin cambiar algo.
    Definitivo(String),
}

pub type R<T> = Result<T, Fallo>;

impl fmt::Display for Fallo {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Fallo::Detenido => write!(f, "Copia detenida"),
            Fallo::Temporal { mensaje, .. } | Fallo::Definitivo(mensaje) => write!(f, "{mensaje}"),
        }
    }
}

impl std::error::Error for Fallo {}

impl From<io::Error> for Fallo {
    fn from(e: io::Error) -> Self {
        // Los lectores que comprueban la detención la transportan dentro de un io::Error.
        if e.get_ref().is_some_and(|i| i.is::<Detenido>()) {
            return Fallo::Detenido;
        }
        Fallo::Definitivo(e.to_string())
    }
}

impl From<zip::result::ZipError> for Fallo {
    fn from(e: zip::result::ZipError) -> Self {
        match e {
            zip::result::ZipError::Io(e) => e.into(),
            otro => Fallo::Definitivo(format!("archivo ZIP: {otro}")),
        }
    }
}

impl From<serde_json::Error> for Fallo {
    fn from(e: serde_json::Error) -> Self {
        Fallo::Definitivo(format!("datos no válidos: {e}"))
    }
}

/// Marca que viaja dentro de un io::Error cuando se detiene la copia a mitad de una lectura.
#[derive(Debug)]
pub struct Detenido;

impl fmt::Display for Detenido {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "detenido")
    }
}

impl std::error::Error for Detenido {}

pub fn error<T>(mensaje: impl Into<String>) -> R<T> {
    Err(Fallo::Definitivo(mensaje.into()))
}

pub trait Contexto<T> {
    /// Antepone una explicación al error, sin perder si era temporal o una detención.
    fn con(self, explicacion: impl FnOnce() -> String) -> R<T>;
}

impl<T, E: Into<Fallo>> Contexto<T> for Result<T, E> {
    fn con(self, explicacion: impl FnOnce() -> String) -> R<T> {
        self.map_err(|e| match e.into() {
            Fallo::Detenido => Fallo::Detenido,
            Fallo::Temporal { mensaje, espera } => {
                Fallo::Temporal { mensaje: format!("{}: {}", explicacion(), mensaje), espera }
            }
            Fallo::Definitivo(m) => Fallo::Definitivo(format!("{}: {}", explicacion(), m)),
        })
    }
}
