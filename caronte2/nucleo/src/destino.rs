//! Copia verificada a una carpeta, disco externo o carpeta de red.

use crate::comprimir::hex;
use crate::error::{error, Contexto, Fallo, R};
use crate::modelo::Volumen;
use crate::plataforma;
use crate::progreso::Progreso;
use md5::Md5;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

const BLOQUE: usize = 1 << 20;

/// Sumas de la copia terminada, calculadas en una sola lectura.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Huellas {
    pub sha256: String,
    pub md5: String,
    /// content_hash de Dropbox: SHA-256 de los SHA-256 de cada bloque de 4 MB.
    pub dropbox: String,
    pub tamano: u64,
}

pub fn huellas(ruta: &Path, progreso: &Progreso) -> R<Huellas> {
    let mut f = progreso.leer(File::open(ruta).con(|| format!("No se puede leer {}", ruta.display()))?);
    let (mut sha, mut md, mut total) = (Sha256::new(), Md5::new(), Sha256::new());
    let mut bloque = vec![0u8; 4 << 20];
    let mut tamano = 0;
    loop {
        let mut n = 0;
        while n < bloque.len() {
            match f.read(&mut bloque[n..])? {
                0 => break,
                k => n += k,
            }
        }
        if n == 0 {
            break;
        }
        sha.update(&bloque[..n]);
        md.update(&bloque[..n]);
        total.update(Sha256::digest(&bloque[..n]));
        tamano += n as u64;
    }
    Ok(Huellas { sha256: hex(&sha.finalize()), md5: hex(&md.finalize()), dropbox: hex(&total.finalize()), tamano })
}

pub enum Lugar {
    Listo(PathBuf),
    /// El disco externo no está conectado. Contiene su nombre.
    FaltaDisco(String),
}

/// Encuentra la carpeta de destino, aunque Windows le haya cambiado la letra al disco.
pub fn ubicar(ruta: &str, volumen: Option<&Volumen>) -> Lugar {
    let Some(v) = volumen.filter(|v| v.serie != 0) else { return Lugar::Listo(PathBuf::from(ruta)) };
    let nombre = if v.etiqueta.is_empty() { format!("el disco de {ruta}") } else { v.etiqueta.clone() };
    if plataforma::volumen(ruta).is_some_and(|x| x.serie == v.serie) {
        return Lugar::Listo(PathBuf::from(ruta));
    }
    match plataforma::raiz_de_serie(v.serie) {
        Some(raiz) => {
            // "H:\Respaldos" -> "Respaldos"
            let resto = ruta.get(2..).unwrap_or("").trim_start_matches(['\\', '/']);
            Lugar::Listo(Path::new(&raiz).join(resto))
        }
        None => Lugar::FaltaDisco(nombre),
    }
}

/// Copia `origen` a la carpeta y la relee del disco para compararla.
/// Mientras se copia se llama `.parcial`: nunca hay un archivo a medias con el nombre final.
pub fn copiar(origen: &Path, h: &Huellas, carpeta: &Path, nombre: &str, progreso: &Progreso) -> R<PathBuf> {
    std::fs::create_dir_all(carpeta).con(|| format!("No se puede usar la carpeta {}", carpeta.display()))?;
    if let Some(e) = plataforma::espacio(carpeta) {
        if e.libre < h.tamano {
            return error(format!(
                "no hay espacio en {}: la copia ocupa {} y quedan {}",
                carpeta.display(), crate::texto::tamano(h.tamano), crate::texto::tamano(e.libre)
            ));
        }
    }
    let destino = carpeta.join(nombre);
    let parcial = carpeta.join(format!("{nombre}.parcial"));
    let resultado = (|| {
        let mut entrada = progreso.leer(File::open(origen)?);
        let mut salida = File::create(&parcial).con(|| format!("No se puede escribir en {}", carpeta.display()))?;
        let mut bloque = vec![0u8; BLOQUE];
        loop {
            let n = entrada.read(&mut bloque)?;
            if n == 0 {
                break;
            }
            salida.write_all(&bloque[..n]).con(|| format!("No se pudo escribir en {}", carpeta.display()))?;
        }
        salida.sync_all()?;
        drop(salida);
        let leida = plataforma::huella_desde_disco(&parcial, progreso)
            .con(|| format!("No se pudo releer la copia en {}", carpeta.display()))?;
        if leida != h.sha256 {
            return error(format!("la copia en {} no es igual a la original; revise ese disco", carpeta.display()));
        }
        std::fs::rename(&parcial, &destino)?;
        Ok(destino.clone())
    })();
    if resultado.is_err() {
        let _ = std::fs::remove_file(&parcial);
    }
    resultado
}

/// Lectura normal con SHA-256; en Windows se prefiere leer sin la memoria intermedia.
pub fn huella_simple(ruta: &Path, progreso: &Progreso) -> R<String> {
    let mut f = progreso.leer(File::open(ruta)?);
    let mut suma = Sha256::new();
    let mut bloque = vec![0u8; BLOQUE];
    loop {
        let n = f.read(&mut bloque)?;
        if n == 0 {
            return Ok::<_, Fallo>(hex(&suma.finalize()));
        }
        suma.update(&bloque[..n]);
    }
}
