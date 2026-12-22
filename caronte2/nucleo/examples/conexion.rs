//! Comprueba la conexión real con cada servicio, con datos inventados: deben rechazarlos.
use nucleo::{modelo::*, nube, progreso::Progreso, telegram};

fn main() {
    nube::PRISA.store(true, std::sync::atomic::Ordering::Relaxed);
    let p = Progreso::de_prueba();
    println!("Telegram:     {}", telegram::enviar("123456789:INVENTADO", "1", "x", &p).unwrap_err());
    for servicio in [Servicio::Dropbox, Servicio::GoogleDrive] {
        let c = Cuenta { servicio, permiso: "inventado".into(), app_id: "inventada".into(), app_secreto: "x".into(), ..Default::default() };
        println!("{:<13} {}", format!("{}:", servicio.nombre()), nube::conectar(&c).unwrap().cuenta(&p).unwrap_err());
    }
}
