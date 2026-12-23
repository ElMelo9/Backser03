//! Servicio de CaronteSync: hace las copias aunque nadie inicie sesión.

mod registro;
#[cfg(windows)]
mod windows;

use nucleo::error::{error, Contexto, R};
use nucleo::nucleo::Central;
use nucleo::plataforma;
use nucleo::protocolo::{pedir, EstadoGeneral, Peticion, Respuesta};
use std::sync::Arc;

const AYUDA: &str = "Uso: caronte-servicio <orden>
  instalar             Instala el servicio y lo arranca (administrador)
  detener              Lo detiene sin quitarlo, para actualizar (administrador)
  estado               Muestra las tareas y su última copia
  copiar <tarea>       Hace una copia ahora
  desinstalar          Detiene y quita el servicio (administrador)
  permitir <usuario>   Deja que ese usuario maneje CaronteSync sin ser administrador
  consola              Trabaja en esta ventana, sin instalar el servicio
  servicio             Lo usa Windows; no se ejecuta a mano";

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let r = match a.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["consola"] => consola(),
        ["permitir", usuario] => permitir(usuario),
        ["estado"] => estado(),
        ["copiar", tarea] => copiar(tarea),
        #[cfg(windows)]
        ["servicio"] => windows::correr(),
        #[cfg(windows)]
        ["instalar"] => windows::instalar(),
        // Desde la ventana: el resultado se ve en un mensaje, no en una consola que se cierra.
        #[cfg(windows)]
        ["instalar", "--avisar"] => windows::instalar_avisando(),
        #[cfg(windows)]
        ["detener"] => windows::detener(),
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
    match std::fs::read(plataforma::carpeta_datos().join("usuarios.json")) {
        Ok(b) => serde_json::from_slice(&b).unwrap_or_default(),
        Err(e) => {
            if e.kind() != std::io::ErrorKind::NotFound {
                log::error!("No se pudo leer usuarios.json: {e}. Solo los administradores podrán manejar CaronteSync.");
            }
            vec![]
        }
    }
}

fn general() -> R<Box<EstadoGeneral>> {
    match pedir(&Peticion::Estado)? {
        Respuesta::Estado(e) => Ok(e),
        _ => error("respuesta inesperada del servicio"),
    }
}

fn estado() -> R<()> {
    let e = general()?;
    println!("CaronteSync {} en marcha", e.version);
    if let Some(c) = &e.en_curso {
        println!("Copiando {}: {:.0} % ({})", c.nombre, c.porcentaje, c.fase);
    }
    for t in &e.tareas {
        println!("- {}: {}", t.nombre, match (t.resultado, t.ultima) {
            (Some(r), Some(f)) => format!("{r:?}, {f}. {}", t.mensaje),
            _ => "sin copias todavía".into(),
        });
    }
    Ok(())
}

/// Pide la copia y espera a que termine.
fn copiar(tarea: &str) -> R<()> {
    let antes = general()?;
    let Some(t) = antes.tareas.iter().find(|t| t.nombre.eq_ignore_ascii_case(tarea)) else { return error(format!("No hay una tarea llamada {tarea}")) };
    pedir(&Peticion::Ejecutar(t.id.clone()))?;
    loop {
        std::thread::sleep(std::time::Duration::from_millis(500));
        let e = general()?;
        let espera = e.en_cola.contains(&t.id) || e.en_curso.as_ref().is_some_and(|c| c.tarea == t.id);
        if e.terminadas > antes.terminadas && !espera {
            let f = e.tareas.iter().find(|x| x.id == t.id);
            let bien = f.is_some_and(|x| x.resultado.is_some_and(|r| r.copio()));
            println!("{}", f.map(|x| format!("{:?}. {}", x.resultado.unwrap_or_default(), x.mensaje)).unwrap_or_default());
            return if bien { Ok(()) } else { error("La copia no terminó bien") };
        }
    }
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
