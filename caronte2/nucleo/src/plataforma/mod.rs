//! Lo que cambia según el sistema. En Windows es lo que se usa de verdad;
//! la versión de Linux existe para poder probar el resto del programa.

use crate::error::R;
use std::path::{Path, PathBuf};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use self::windows::*;

#[cfg(not(windows))]
mod otro;
#[cfg(not(windows))]
pub use self::otro::*;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Espacio {
    pub libre: u64,
    pub total: u64,
}

/// Foto del disco (VSS) para leer archivos en uso. Se borra al soltarla.
pub struct Instantanea {
    pub ruta: PathBuf,
    al_soltar: Option<Box<dyn FnOnce() + Send>>,
}

impl Drop for Instantanea {
    fn drop(&mut self) {
        if let Some(f) = self.al_soltar.take() {
            f();
        }
    }
}

/// Carpeta de datos: configuración, estado, historial y registro.
pub fn carpeta_datos() -> PathBuf {
    if let Some(d) = std::env::var_os("CARONTE_DATOS") {
        return d.into();
    }
    if cfg!(windows) {
        let base = std::env::var_os("ProgramData").unwrap_or_else(|| r"C:\ProgramData".into());
        Path::new(&base).join("CaronteSync")
    } else {
        "/var/lib/carontesync".into()
    }
}

/// Escribe un archivo completo o nada: un corte de luz no lo deja a medias.
pub fn escribir_entero(ruta: &Path, datos: &[u8]) -> R<()> {
    use std::io::Write;
    let nuevo = ruta.with_extension("nuevo");
    let mut f = std::fs::File::create(&nuevo)?;
    f.write_all(datos)?;
    f.sync_all()?;
    drop(f);
    let mut intentos = 0;
    loop {
        match std::fs::rename(&nuevo, ruta) {
            Ok(()) => return Ok(()),
            // Un antivirus puede tener el archivo abierto un instante.
            Err(_) if intentos < 10 => {
                intentos += 1;
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            Err(e) => return Err(e.into()),
        }
    }
}
