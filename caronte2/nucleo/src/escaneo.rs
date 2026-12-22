//! Lista los archivos de la carpeta de origen.

use crate::error::{Contexto, R};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

#[derive(Debug, Clone)]
pub struct Entrada {
    /// Relativa al origen, con '/' como separador.
    pub rel: String,
    pub ruta: PathBuf,
    pub tamano: u64,
    /// Milisegundos desde 1970.
    pub modificado: i64,
    pub carpeta: bool,
}

pub fn modificado(m: &std::fs::Metadata) -> i64 {
    match m.modified().map(|t| t.duration_since(UNIX_EPOCH)) {
        Ok(Ok(d)) => d.as_millis() as i64,
        Ok(Err(antes)) => -(antes.duration().as_millis() as i64),
        Err(_) => 0,
    }
}

/// Recorre `origen`. Lo que no se puede leer va a `avisos`; no corta la copia.
/// `omitir` son carpetas que no se copian (destinos dentro del origen).
pub fn escanear(origen: &Path, excluir: &[String], omitir: &[PathBuf], avisos: &mut Vec<String>) -> R<Vec<Entrada>> {
    let patrones: Vec<String> = excluir.iter().map(|p| p.trim().to_lowercase().replace('\\', "/"))
        .filter(|p| !p.is_empty()).collect();
    let omitir: Vec<String> = omitir.iter().map(|p| normal(p)).collect();
    std::fs::read_dir(origen).con(|| format!("No se puede leer la carpeta {}", origen.display()))?;
    let mut salida = vec![];
    let mut pendientes = vec![(origen.to_path_buf(), String::new())];
    while let Some((carpeta, prefijo)) = pendientes.pop() {
        let lista = match std::fs::read_dir(&carpeta) {
            Ok(l) => l,
            Err(e) => {
                avisos.push(format!("{prefijo}: no se pudo leer la carpeta ({e})"));
                continue;
            }
        };
        for elemento in lista {
            let elemento = match elemento {
                Ok(e) => e,
                Err(e) => {
                    avisos.push(format!("{prefijo}: {e}"));
                    continue;
                }
            };
            let nombre = elemento.file_name().to_string_lossy().into_owned();
            let rel = if prefijo.is_empty() { nombre.clone() } else { format!("{prefijo}/{nombre}") };
            if excluido(&patrones, &nombre, &rel) {
                continue;
            }
            let ruta = elemento.path();
            // metadata() de DirEntry no sigue enlaces: un enlace hacia arriba no crea un bucle.
            let m = match elemento.metadata() {
                Ok(m) => m,
                Err(e) => {
                    avisos.push(format!("{rel}: {e}"));
                    continue;
                }
            };
            if m.file_type().is_symlink() {
                avisos.push(format!("{rel}: es un acceso a otra carpeta o archivo; no se sigue"));
                continue;
            }
            if m.is_dir() {
                if omitir.contains(&normal(&ruta)) {
                    continue;
                }
                salida.push(Entrada { rel: rel.clone(), ruta: ruta.clone(), tamano: 0, modificado: modificado(&m), carpeta: true });
                pendientes.push((ruta, rel));
            } else if m.is_file() {
                salida.push(Entrada { rel, ruta, tamano: m.len(), modificado: modificado(&m), carpeta: false });
            }
        }
    }
    salida.sort_by(|a, b| a.rel.cmp(&b.rel));
    Ok(salida)
}

fn normal(p: &Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/");
    let s = s.trim_end_matches('/').to_string();
    if cfg!(windows) { s.to_lowercase() } else { s }
}

fn excluido(patrones: &[String], nombre: &str, rel: &str) -> bool {
    let (nombre, rel) = (nombre.to_lowercase(), rel.to_lowercase());
    patrones.iter().any(|p| {
        let p = p.trim_end_matches('/');
        if p.contains('/') { coincide(p.trim_start_matches('/'), &rel) } else { coincide(p, &nombre) }
    })
}

/// Comodines `*` y `?`, sin distinguir mayúsculas (se pasan ya en minúsculas).
pub fn coincide(patron: &str, texto: &str) -> bool {
    let (p, t): (Vec<char>, Vec<char>) = (patron.chars().collect(), texto.chars().collect());
    let (mut i, mut j) = (0, 0);
    let mut vuelta: Option<(usize, usize)> = None;
    while j < t.len() {
        if i < p.len() && p[i] == '*' {
            vuelta = Some((i, j));
            i += 1;
        } else if i < p.len() && (p[i] == '?' || p[i] == t[j]) {
            i += 1;
            j += 1;
        } else if let Some((vi, vj)) = vuelta {
            i = vi + 1;
            j = vj + 1;
            vuelta = Some((vi, vj + 1));
        } else {
            return false;
        }
    }
    p[i..].iter().all(|&c| c == '*')
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn comodines() {
        assert!(coincide("*.tmp", "hoja.tmp"));
        assert!(coincide("~$*", "~$informe.docx"));
        assert!(coincide("a*b?c", "axxbxxbyc"));
        assert!(!coincide("*.tmp", "hoja.tmpx"));
        assert!(coincide("*", ""));
    }

    #[test]
    fn excluye_por_nombre_y_por_ruta() {
        let p = vec!["node_modules".to_string(), "viejos/*.bak".into()];
        assert!(excluido(&p, "node_modules", "web/node_modules"));
        assert!(excluido(&p, "a.bak", "viejos/A.bak"));
        assert!(!excluido(&p, "a.bak", "nuevos/a.bak"));
    }
}
