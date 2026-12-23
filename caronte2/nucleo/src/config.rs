//! Guarda la configuración y el estado. En el disco, las claves van cifradas.

use crate::error::{Contexto, R};
use crate::historial::Resultado;
use crate::modelo::{Config, Destino, SIN_CAMBIOS};
use crate::plataforma;
use chrono::{NaiveDate, NaiveDateTime};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Estado {
    pub tareas: BTreeMap<String, EstadoTarea>,
    pub pausa: Option<NaiveDateTime>,
    pub resumen: Option<NaiveDate>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct EstadoTarea {
    /// Desde cuándo se cuenta el próximo turno: el último arranque, o cuando se guardó la tarea.
    pub referencia: Option<NaiveDateTime>,
    pub copias: Vec<Copia>,
    pub ultima: Option<Ultima>,
    pub ultima_correcta: Option<NaiveDateTime>,
    /// Destinos que esperan a que se conecte su disco.
    pub faltan: Vec<String>,
    pub reintento: Option<Reintento>,
    pub atraso_avisado: bool,
    /// Veces seguidas que la copia empezó y no llegó a terminar porque se apagó el equipo.
    pub cortadas: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Reintento {
    pub cuando: NaiveDateTime,
    pub numero: u32,
    pub destinos: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Ultima {
    pub fecha: NaiveDateTime,
    pub resultado: Resultado,
    pub mensaje: String,
}

/// Una copia que está en un destino. Solo se borran las que figuran aquí.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Copia {
    pub destino: String,
    /// Carpeta configurada cuando se hizo.
    pub carpeta: String,
    pub nombre: String,
    pub fecha: NaiveDateTime,
    pub tamano: u64,
    /// Identificador en la nube; vacío en una carpeta.
    #[serde(default)]
    pub id: String,
}

fn leer<T: DeserializeOwned + Default>(ruta: &Path) -> R<T> {
    match std::fs::read(ruta) {
        Ok(b) => serde_json::from_slice(&b).con(|| format!("{} está dañado", ruta.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(e).con(|| format!("No se puede leer {}", ruta.display())),
    }
}

pub fn leer_estado(ruta: &Path) -> Estado {
    leer(ruta).unwrap_or_else(|e| {
        // El estado se puede rehacer; la configuración no. No se copian borrados: solo se deja
        // de limpiar lo que ya no se conoce.
        log::error!("{e}. Se empieza con un estado nuevo.");
        let _ = std::fs::rename(ruta, ruta.with_extension("danado"));
        Estado::default()
    })
}

pub fn guardar_estado(ruta: &Path, e: &Estado) -> R<()> {
    plataforma::escribir_entero(ruta, &serde_json::to_vec_pretty(e)?)
}

/// Lee la configuración con las claves descifradas.
pub fn leer_config(ruta: &Path) -> R<Config> {
    let mut c: Config = leer(ruta)?;
    c.secretos(|s| {
        if let Some(x) = s.strip_prefix("dpapi:") {
            *s = plataforma::desproteger(x).unwrap_or_else(|e| {
                log::error!("No se pudo descifrar una clave guardada: {e}");
                String::new()
            });
        }
    });
    Ok(c)
}

pub fn guardar_config(ruta: &Path, c: &Config) -> R<()> {
    let mut c = c.clone();
    let mut fallo = None;
    c.secretos(|s| {
        if !s.is_empty() {
            match plataforma::proteger(s) {
                Ok(x) => *s = format!("dpapi:{x}"),
                Err(e) => fallo = Some(e),
            }
        }
    });
    if let Some(e) = fallo {
        return Err(e).con(|| "No se pudieron cifrar las claves".into());
    }
    plataforma::escribir_entero(ruta, &serde_json::to_vec_pretty(&c)?)
}

/// La ventana nunca recibe las claves, solo si hay una guardada.
pub fn ocultar(c: &Config) -> Config {
    let mut c = c.clone();
    c.secretos(|s| {
        if !s.is_empty() {
            *s = SIN_CAMBIOS.into();
        }
    });
    c
}

/// Repone las claves que la ventana devolvió sin cambiar.
pub fn reponer_tarea(nueva: &mut crate::modelo::Tarea, vieja: Option<&crate::modelo::Tarea>) {
    if nueva.clave == SIN_CAMBIOS {
        nueva.clave = vieja.map(|v| v.clave.clone()).unwrap_or_default();
    }
    for d in &mut nueva.destinos {
        if let Destino::Ruta { id, clave, .. } = d {
            if clave == SIN_CAMBIOS {
                *clave = vieja.and_then(|v| v.destinos.iter().find(|x| x.id() == id))
                    .and_then(|x| if let Destino::Ruta { clave, .. } = x { Some(clave.clone()) } else { None })
                    .unwrap_or_default();
            }
        }
    }
}
