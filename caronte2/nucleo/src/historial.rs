//! Una línea de JSON por copia hecha.

use crate::error::R;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::Path;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum Resultado {
    #[default]
    Correcta,
    ConAvisos,
    EsperaDisco,
    Error,
    Detenida,
}

impl Resultado {
    pub fn copio(self) -> bool {
        matches!(self, Resultado::Correcta | Resultado::ConAvisos)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct Paso {
    pub nombre: String,
    pub detalle: String,
    pub segundos: u64,
    pub bien: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct Ejecucion {
    pub tarea: String,
    pub nombre: String,
    /// "2026-12-22T20:00:00", hora local.
    pub inicio: String,
    pub segundos: u64,
    pub resultado: Resultado,
    pub mensaje: String,
    pub archivo: String,
    pub originales: u64,
    pub tamano: u64,
    pub nuevos: usize,
    pub reutilizados: usize,
    pub pasos: Vec<Paso>,
    pub avisos: Vec<String>,
    /// Carpeta o página donde quedó la copia, para abrirla.
    pub lugar: String,
    /// Discos externos que ya recibieron su copia y se pueden retirar.
    pub retirar: Vec<String>,
}

const MAXIMO: usize = 5000;

pub fn anotar(ruta: &Path, e: &Ejecucion) -> R<()> {
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(ruta)?;
    f.write_all((serde_json::to_string(e)? + "\n").as_bytes())?;
    if f.metadata()?.len() > 20 << 20 {
        drop(f);
        let texto = std::fs::read_to_string(ruta)?;
        let lineas: Vec<_> = texto.lines().collect();
        let resto = lineas[lineas.len().saturating_sub(MAXIMO)..].join("\n") + "\n";
        crate::plataforma::escribir_entero(ruta, resto.as_bytes())?;
    }
    Ok(())
}

/// Las más recientes primero.
pub fn leer(ruta: &Path, limite: usize) -> Vec<Ejecucion> {
    let texto = std::fs::read(ruta).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    texto.lines().rev().filter_map(|l| serde_json::from_str(l).ok()).take(limite).collect()
}
