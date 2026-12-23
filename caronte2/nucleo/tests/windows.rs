//! Lo que solo pasa en Windows.
#![cfg(windows)]

mod comun;
use comun::*;
use nucleo::config::EstadoTarea;
use nucleo::destino::{ubicar, Lugar};
use nucleo::historial::Resultado;
use nucleo::modelo::*;
use nucleo::motor::{ejecutar, Trabajo};
use nucleo::nube::Limite;
use nucleo::plataforma;
use nucleo::progreso::Progreso;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

fn copiar(t: &Temporal, estado: &mut EstadoTarea, formato: Formato, clave: &str) -> nucleo::historial::Ejecucion {
    let tarea = Tarea {
        id: "t".into(), nombre: "Prueba".into(), origen: t.0.join("origen").to_string_lossy().into(), formato, clave: clave.into(),
        destinos: vec![Destino::Ruta { id: "d".into(), ruta: t.0.join("disco").to_string_lossy().into(), volumen: None, usuario: "".into(), clave: "".into() }],
        ..Default::default()
    };
    let config = Config { tareas: vec![tarea], ..Default::default() };
    let tr = Trabajo { config: &config, tarea: &config.tareas[0], solo: None, tolerar_faltantes: false, temporal: t.0.join("tmp"), manifiesto: t.0.join("m.json"),
                       ahora: chrono::Local::now().naive_local(), limite: Limite::nuevo(None) };
    std::thread::sleep(std::time::Duration::from_millis(1100));     // el nombre lleva los segundos
    ejecutar(&tr, estado, &Progreso::de_prueba()).ejecucion
}

#[test]
fn claves_con_dpapi() {
    let s = plataforma::proteger("contraseña ñ €").unwrap();
    assert!(!s.contains("contra"));
    assert_eq!(plataforma::desproteger(&s).unwrap(), "contraseña ñ €");
    assert!(plataforma::desproteger("AAAA").is_err());
}

#[test]
fn habla_por_la_tuberia() {
    plataforma::servir(&["S-1-5-11".into(), "no es un SID;(A;;GA;;;WD)".into()], |l| format!("eco {}", l.trim())).unwrap();
    // Wine no respeta esta protección; Windows sí.
    if !Path::new(r"C:\windows\system32\winecfg.exe").exists() {
        assert!(plataforma::servir(&[], |_| String::new()).is_err(), "no puede haber dos servicios");
    }
    let hilos: Vec<_> = (0..20).map(|i| std::thread::spawn(move || {
        let grande = format!("{i}-{}", "x".repeat(200_000));
        assert_eq!(plataforma::pedir(&grande).unwrap().trim(), format!("eco {grande}"));
    })).collect();
    hilos.into_iter().for_each(|h| h.join().unwrap());
}

#[test]
fn reconoce_el_disco_y_su_espacio() {
    let v = plataforma::volumen(r"C:\Windows").unwrap();
    assert!(plataforma::espacio(Path::new(r"C:\no\existe\todavía")).unwrap().total > 0);
    if v.serie != 0 {
        // La misma serie, pero configurada cuando el disco tenía otra letra.
        assert!(plataforma::raiz_de_serie(v.serie).is_some());
        let Lugar::Listo(p) = ubicar(r"Q:\Respaldos\Año", Some(&v)) else { panic!() };
        assert!(p.ends_with(r"Respaldos\Año") && !p.starts_with("Q:"), "{p:?}");
    }
    let otro = Volumen { serie: 0x1234_5678, etiqueta: "Disco B".into(), externo: true };
    assert!(matches!(ubicar(r"C:\Respaldos", Some(&otro)), Lugar::FaltaDisco(n) if n == "Disco B"));
    assert_eq!(plataforma::ruta_real(r"C:\Windows"), r"C:\Windows");
}

/// Con instantáneas (Windows real, como administrador) se copia la versión actual. Sin ellas
/// (Wine), se conserva la de la copia anterior y se avisa.
#[test]
fn un_archivo_en_uso() {
    let t = Temporal::nueva();
    let uso = t.escribir("origen/libro.xlsx", "primera versión");
    t.escribir("origen/otro.txt", "x");
    let hay_instantaneas = plataforma::instantanea(&t.0.join("origen")).is_ok();
    println!("instantáneas: {hay_instantaneas}");
    let guardado = |r: &nucleo::historial::Ejecucion| {
        let f = std::fs::File::open(t.0.join("disco").join(&r.archivo)).unwrap();
        let mut texto = String::new();
        std::io::Read::read_to_string(&mut zip::ZipArchive::new(f).unwrap().by_name("libro.xlsx").unwrap(), &mut texto).unwrap();
        texto
    };
    let mut e = EstadoTarea::default();
    assert_eq!(copiar(&t, &mut e, Formato::Zip, "").resultado, Resultado::Correcta);
    std::fs::write(&uso, "segunda versión").unwrap();
    // Abierto sin compartir, como hace Excel o SQL Server.
    let tomado = std::fs::OpenOptions::new().read(true).write(true).share_mode(0).open(&uso).unwrap();
    let r = copiar(&t, &mut e, Formato::Zip, "");
    if hay_instantaneas {
        assert_eq!((r.resultado, r.nuevos, r.avisos.len()), (Resultado::Correcta, 1, 0), "{r:?}");
        assert_eq!(guardado(&r), "segunda versión");
    } else {
        assert_eq!(r.resultado, Resultado::ConAvisos, "{r:?}");
        assert!(r.avisos[0].contains("se conservó la versión de la copia anterior"), "{:?}", r.avisos);
        assert_eq!(guardado(&r), "primera versión");
    }
    // Uno que se comparte para lectura se copia normalmente.
    drop(tomado);
    std::fs::write(&uso, "tercera versión").unwrap();
    let _compartido = std::fs::OpenOptions::new().append(true).open(&uso).unwrap();
    let r = copiar(&t, &mut e, Formato::Zip, "");
    assert_eq!((r.resultado, r.nuevos), (Resultado::Correcta, 1), "{r:?}");
    assert_eq!(guardado(&r), "tercera versión");
}

#[test]
fn rutas_largas_con_acentos() {
    let t = Temporal::nueva();
    let mut d = PathBuf::from("origen");
    for i in 0..12 {
        d.push(format!("Carpeta con un nombre largo número {i}"));
    }
    let p = t.0.join(&d);
    std::fs::create_dir_all(&p).unwrap();
    std::fs::write(p.join("año ñandú.txt"), "hola").unwrap();
    assert!(p.to_string_lossy().len() > 400);
    let r = copiar(&t, &mut Default::default(), Formato::Zip, "k");
    assert_eq!((r.resultado, r.nuevos), (Resultado::Correcta, 1), "{r:?}");
}

#[test]
fn siete_z_de_windows_con_clave_y_acentos() {
    if nucleo::externo::programa(Formato::SieteZ).is_err() {
        return println!("falta 7za.exe junto a la prueba");
    }
    let t = Temporal::nueva();
    t.escribir("origen/Año/ñandú.txt", "hola");
    t.escribir("origen/b.txt", "b");
    let mut e = EstadoTarea::default();
    for _ in 0..2 {
        let r = copiar(&t, &mut e, Formato::SieteZ, "clave ñ 1");
        assert_eq!(r.resultado, Resultado::Correcta, "{r:?}");
        // La clave debe ser la misma si se escribe a mano en 7-Zip.
        let s = std::process::Command::new(nucleo::externo::programa(Formato::SieteZ).unwrap())
            .args(["t", "-pclave ñ 1"]).arg(t.0.join("disco").join(&r.archivo)).output().unwrap();
        assert!(s.status.success(), "{}", String::from_utf8_lossy(&s.stdout));
        t.escribir("origen/b.txt", "bb");
    }
}
