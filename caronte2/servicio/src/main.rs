//! Servicio de CaronteSync: hace las copias aunque nadie inicie sesión.

mod registro;
#[cfg(windows)]
mod windows;

use nucleo::error::{Contexto, R};
use nucleo::nucleo::Central;
use nucleo::plataforma;
use std::sync::Arc;

const AYUDA: &str = "Uso: caronte-servicio <orden>
  instalar             Instala el servicio y lo arranca (administrador)
  desinstalar          Detiene y quita el servicio (administrador)
  permitir <usuario>   Deja que ese usuario maneje CaronteSync sin ser administrador
  consola              Trabaja en esta ventana, sin instalar el servicio
  servicio             Lo usa Windows; no se ejecuta a mano";

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let r = match a.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["consola"] => consola(),
        ["permitir", usuario] => permitir(usuario),
        #[cfg(windows)]
        ["servicio"] => windows::correr(),
        #[cfg(windows)]
        ["instalar"] => windows::instalar(),
        #[cfg(windows)]
        ["desinstalar"] => windows::desinstalar(),
        ["--version"] => {
            println!("CaronteSync {}", nucleo::VERSION);
            Ok(())
        }
        _ => {
            println!("{AYUDA}");
            std::process::exit(2);
        }
    };
    if let Err(e) = r {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

/// Pone todo a funcionar. Devuelve el control enseguida.
fn arrancar(en_consola: bool) -> R<Arc<Central>> {
    plataforma::preparar_proceso();
    let carpeta = plataforma::carpeta_datos();
    std::fs::create_dir_all(&carpeta).con(|| format!("No se puede usar {}", carpeta.display()))?;
    registro::iniciar(&carpeta, en_consola);
    #[cfg(feature = "pruebas")]
    if let Ok(s) = std::env::var("CARONTE_SERVIDOR") {
        log::warn!("Versión de prueba: las nubes van a {s}");
        nucleo::nube::usar_servidor(&s);
    }
    let r = (|| {
        let central = Central::abrir(&carpeta)?;
        let c = central.clone();
        plataforma::servir(&permitidos(), move |linea| c.atender(linea))?;
        central.arrancar();
        log::info!("CaronteSync {} en marcha", nucleo::VERSION);
        Ok(central)
    })();
    r.inspect_err(|e| log::error!("No se pudo arrancar: {e}"))
}

fn consola() -> R<()> {
    let _central = arrancar(true)?;
    loop {
        std::thread::park();
    }
}

fn permitidos() -> Vec<String> {
    std::fs::read(plataforma::carpeta_datos().join("usuarios.json")).ok()
        .and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn permitir(usuario: &str) -> R<()> {
    std::fs::create_dir_all(plataforma::carpeta_datos())?;
    let sid = plataforma::permitir_usuario(usuario)?;
    let mut v = permitidos();
    if !v.contains(&sid) {
        v.push(sid);
        let ruta = plataforma::carpeta_datos().join("usuarios.json");
        plataforma::escribir_entero(&ruta, &serde_json::to_vec(&v)?)?;
    }
    println!("Listo. Reinicie el servicio para que tenga efecto.");
    Ok(())
}
