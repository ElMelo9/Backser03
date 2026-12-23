//! Un antivirus o un disco lento demoran cada apertura: la espera de un archivo no debe
//! sumarse a la de otro. Va sola en su proceso porque mide tiempo y cambia un ajuste global.

mod comun;
use comun::*;
use nucleo::comprimir::{crear_zip, verificar_zip, DEMORA_MS};
use nucleo::error::error;
use nucleo::escaneo::escanear;
use nucleo::progreso::Progreso;

#[test]
fn muchos_archivos_con_aperturas_lentas() {
    let t = Temporal::nueva();
    for i in 0..240 {
        t.escribir(&format!("origen/{}/p{i}.js", i % 9), format!("var x{i} = {i};").repeat(50));
    }
    let mut avisos = vec![];
    let entradas = escanear(&t.0.join("origen"), &[], &[], &mut avisos).unwrap();
    let p = Progreso::de_prueba();
    DEMORA_MS.store(50, std::sync::atomic::Ordering::Relaxed);
    let reloj = std::time::Instant::now();
    let (m, cuenta) = crear_zip(&entradas, &t.0.join("a.zip"), None, "", &mut || error("no hace falta"), &p, &mut avisos).unwrap();
    let ms = reloj.elapsed().as_millis();
    assert_eq!((cuenta.nuevos, avisos.len()), (240, 0));
    verificar_zip(&t.0.join("a.zip"), &m, "", &p).unwrap();
    // De a uno, solo las esperas sumarían 12 segundos.
    assert!(ms < 3000, "tardó {ms} ms");
    println!("{ms} ms");
}
