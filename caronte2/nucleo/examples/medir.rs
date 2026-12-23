//! Mide una copia real: cargo run --release --example medir -- ORIGEN DESTINO [clave]
use chrono::Local;
use nucleo::{modelo::*, motor::{ejecutar, Trabajo}, nube::Limite, progreso::Progreso};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let tarea = Tarea {
        id: "medir".into(), nombre: "Medir".into(), origen: a[1].clone(), clave: a.get(3).cloned().unwrap_or_default(),
        destinos: vec![Destino::Ruta { id: "d".into(), ruta: a[2].clone(), volumen: None, usuario: "".into(), clave: "".into() }], ..Default::default()
    };
    let config = Config { tareas: vec![tarea], ..Default::default() };
    let tmp = std::env::temp_dir().join("caronte-medir");
    let mut estado = Default::default();
    for vuelta in 1..=2 {
        let t = Trabajo { config: &config, tarea: &config.tareas[0], solo: None, tolerar_faltantes: false, temporal: tmp.clone(),
                          manifiesto: tmp.join("m.json"), ahora: Local::now().naive_local(), limite: Limite::nuevo(None) };
        if vuelta == 1 { let _ = std::fs::remove_dir_all(&tmp); }
        std::fs::create_dir_all(&tmp).unwrap();
        let p = Progreso::de_prueba();
        let q = p.clone();
        // Cuánto dura cada fase, con más detalle que los segundos del historial.
        let fin = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let f2 = fin.clone();
        let h = std::thread::spawn(move || {
            let mut fases: Vec<(String, u32)> = vec![];
            while !f2.load(std::sync::atomic::Ordering::Relaxed) {
                let f = q.ver().fase;
                match fases.last_mut() { Some(u) if u.0 == f => u.1 += 5, _ => fases.push((f, 5)) }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            fases
        });
        let r = std::time::Instant::now();
        let e = ejecutar(&t, &mut estado, &p).ejecucion;
        let ms = r.elapsed().as_millis();
        fin.store(true, std::sync::atomic::Ordering::Relaxed);
        println!("copia {vuelta}: {ms} ms {:?} nuevos={} reutilizados={} {}", e.resultado, e.nuevos, e.reutilizados, e.mensaje);
        h.join().unwrap().iter().for_each(|f| println!("    {:<28} {:>6} ms", f.0, f.1));
        std::thread::sleep(std::time::Duration::from_millis(1100));
    }
}
