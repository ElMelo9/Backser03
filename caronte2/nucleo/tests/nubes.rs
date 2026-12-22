//! Subidas a un servidor que imita Dropbox, Google Drive y Telegram.
//! Todas en una sola prueba por servicio: las direcciones son globales del proceso.

mod comun;
use comun::*;
use nucleo::config::EstadoTarea;
use nucleo::destino::huellas;
use nucleo::error::Fallo;
use nucleo::historial::Resultado;
use nucleo::modelo::*;
use nucleo::motor::{ejecutar, Trabajo};
use nucleo::nube::{self, Limite, Subida, PRISA};
use nucleo::progreso::Progreso;
use nucleo::telegram;
use std::sync::atomic::Ordering;
use std::sync::{Mutex, MutexGuard, OnceLock};

/// Un servidor para todas, y de a una prueba por vez.
fn preparar() -> (MutexGuard<'static, ()>, Compartida) {
    static UNO: Mutex<()> = Mutex::new(());
    static S: OnceLock<Compartida> = OnceLock::new();
    let g = UNO.lock().unwrap_or_else(|e| e.into_inner());
    let n = S.get_or_init(|| {
        let (base, n) = arrancar();
        nube::usar_servidor(&base);
        PRISA.store(true, Ordering::Relaxed);
        n
    }).clone();
    *n.lock().unwrap() = Nube::default();
    (g, n)
}

fn cuenta(servicio: Servicio) -> Cuenta {
    Cuenta { id: "c".into(), servicio, permiso: "PERMISO".into(), app_id: "app".into(), app_secreto: "s".into(), ..Default::default() }
}

fn subir(servicio: Servicio, datos: &[u8], nombre: &str) -> Result<String, Fallo> {
    let t = Temporal::nueva();
    let ruta = t.escribir("a.zip", datos);
    let p = Progreso::de_prueba();
    let h = huellas(&ruta, &p).unwrap();
    nube::conectar(&cuenta(servicio)).unwrap().subir(&Subida {
        ruta: &ruta, huellas: &h, carpeta: "/Respaldos/Año 2026", nombre, progreso: &p, limite: &Limite::nuevo(None),
    })
}

const GRANDE: usize = (16 << 20) * 2 + 12345;

#[test]
fn dropbox() {
    let (_g, n) = preparar();
    // Chico, con acentos, y con el permiso temporal vencido a mitad.
    n.lock().unwrap().vencer = 1;
    let id = subir(Servicio::Dropbox, b"hola", "copia ñ.zip").unwrap();
    assert_eq!(id, "/Respaldos/Año 2026/copia ñ.zip");
    assert_eq!(n.lock().unwrap().dropbox[&id], b"hola");
    // Grande, con cortes y una respuesta perdida.
    let datos = azar(GRANDE);
    n.lock().unwrap().fallar = 3;
    n.lock().unwrap().perder_respuesta = true;
    let id = subir(Servicio::Dropbox, &datos, "grande.zip").unwrap();
    assert!(n.lock().unwrap().dropbox[&id] == datos);
    // Un tamaño justo de una y de dos partes.
    for partes in [1, 2] {
        let datos = azar((16 << 20) * partes);
        let id = subir(Servicio::Dropbox, &datos, "justo.zip").unwrap();
        assert!(n.lock().unwrap().dropbox[&id] == datos);
    }
    // Llegó distinto: no se da por bueno.
    n.lock().unwrap().corromper = true;
    assert!(subir(Servicio::Dropbox, b"hola", "x.zip").unwrap_err().to_string().contains("no es igual"));
    n.lock().unwrap().corromper = false;
    n.lock().unwrap().sin_espacio = true;
    assert_eq!(subir(Servicio::Dropbox, b"hola", "x.zip").unwrap_err().to_string(), "no queda espacio en Dropbox");
    n.lock().unwrap().sin_espacio = false;
    // El servicio caído mucho rato es un fallo temporal: se reintentará más tarde.
    n.lock().unwrap().fallar = 100;
    assert!(matches!(subir(Servicio::Dropbox, b"hola", "x.zip"), Err(Fallo::Temporal { .. })));
    // Borrar, y borrar algo que ya no está.
    let d = nube::conectar(&cuenta(Servicio::Dropbox)).unwrap();
    let p = Progreso::de_prueba();
    d.borrar("/Respaldos/Año 2026/grande.zip", &p).unwrap();
    d.borrar("/Respaldos/Año 2026/grande.zip", &p).unwrap();
    assert!(!n.lock().unwrap().dropbox.contains_key("/Respaldos/Año 2026/grande.zip"));
    assert_eq!(d.cuenta(&p).unwrap().titular, "ana@empresa.com");
    // Permiso retirado
    let mal = Cuenta { permiso: "OTRO".into(), ..cuenta(Servicio::Dropbox) };
    assert!(nube::conectar(&mal).unwrap().cuenta(&p).unwrap_err().to_string().contains("Vuelva a vincular"));
}

#[test]
fn google_drive() {
    let (_g, n) = preparar();
    n.lock().unwrap().vencer = 1;
    let id = subir(Servicio::GoogleDrive, b"hola", "copia d'ñ.zip").unwrap();
    {
        let n = n.lock().unwrap();
        let (nombre, padre, datos) = &n.drive[&id];
        assert_eq!((nombre.as_str(), datos.as_deref()), ("copia d'ñ.zip", Some(&b"hola"[..])));
        assert_eq!(n.drive[padre].0, "Año 2026");
        assert_eq!(n.drive[&n.drive[padre].1].0, "Respaldos");
    }
    let datos = azar(GRANDE);
    n.lock().unwrap().fallar = 3;
    n.lock().unwrap().perder_respuesta = true;
    let id = subir(Servicio::GoogleDrive, &datos, "grande.zip").unwrap();
    assert!(n.lock().unwrap().drive[&id].2.as_ref().unwrap() == &datos);
    assert_eq!(n.lock().unwrap().drive.values().filter(|v| v.2.is_none()).count(), 2, "no repite las carpetas");
    n.lock().unwrap().corromper = true;
    assert!(subir(Servicio::GoogleDrive, b"hola", "x.zip").unwrap_err().to_string().contains("no es igual"));
    n.lock().unwrap().corromper = false;
    n.lock().unwrap().sin_espacio = true;
    assert_eq!(subir(Servicio::GoogleDrive, b"hola", "x.zip").unwrap_err().to_string(), "no queda espacio en Google Drive");
    n.lock().unwrap().sin_espacio = false;
    let d = nube::conectar(&cuenta(Servicio::GoogleDrive)).unwrap();
    let p = Progreso::de_prueba();
    d.borrar(&id, &p).unwrap();
    d.borrar(&id, &p).unwrap();
    assert_eq!(d.cuenta(&p).unwrap().total, Some(100));
}

#[test]
fn solo_nube_reutiliza_y_limpia() {
    let (_g, n) = preparar();
    let t = Temporal::nueva();
    t.escribir("origen/a.txt", "a".repeat(1000));
    t.escribir("origen/b.txt", "b".repeat(1000));
    let tarea = Tarea {
        id: "t".into(), nombre: "Nube".into(), origen: t.0.join("origen").to_string_lossy().into(),
        destinos: vec![Destino::Nube { id: "d".into(), cuenta: "c".into(), carpeta: "/Copias".into() }],
        guardar: Guardar { todas: false, diarias: 2, semanales: 0, mensuales: 0 }, ..Default::default()
    };
    let config = Config { tareas: vec![tarea], cuentas: vec![cuenta(Servicio::Dropbox)], ..Default::default() };
    let mut estado = EstadoTarea::default();
    let mut ahora = chrono::NaiveDate::from_ymd_opt(2026, 12, 1).unwrap().and_hms_opt(3, 0, 0).unwrap();
    for vuelta in 0..4 {
        let tr = Trabajo { config: &config, tarea: &config.tareas[0], solo: None, tolerar_faltantes: false, temporal: t.0.join("tmp"),
                           manifiesto: t.0.join("m.json"), ahora, limite: Limite::nuevo(None) };
        let e = ejecutar(&tr, &mut estado, &Progreso::de_prueba()).ejecucion;
        assert_eq!(e.resultado, Resultado::Correcta, "{e:?}");
        assert_eq!(e.reutilizados, if vuelta == 0 { 0 } else { 2 }, "guarda la última aquí para no bajarla");
        ahora += chrono::Duration::days(1);
    }
    assert_eq!(n.lock().unwrap().dropbox.keys().collect::<Vec<_>>(), ["/Copias/Nube_2026-12-03_03-00-00.zip", "/Copias/Nube_2026-12-04_03-00-00.zip"]);
    assert_eq!(listar(&t.0.join("tmp")), ["base_t.zip"]);
}

#[test]
fn limite_de_velocidad() {
    let (_g, _n) = preparar();
    let t = Temporal::nueva();
    let ruta = t.escribir("a.zip", azar(1_000_000));
    let p = Progreso::de_prueba();
    let h = huellas(&ruta, &p).unwrap();
    let reloj = std::time::Instant::now();
    nube::conectar(&cuenta(Servicio::Dropbox)).unwrap().subir(&Subida {
        ruta: &ruta, huellas: &h, carpeta: "", nombre: "a.zip", progreso: &p, limite: &Limite::nuevo(Some(8)),
    }).unwrap();
    let s = reloj.elapsed().as_secs_f64();
    assert!((0.7..2.0).contains(&s), "1 MB a 8 Mbps debe tardar cerca de 1 s, tardó {s}");
}

#[test]
fn avisos_de_telegram() {
    let (_g, n) = preparar();
    let p = Progreso::de_prueba();
    telegram::enviar("1:BUENO", "7", "✅ copia & más", &p).unwrap();
    assert_eq!(n.lock().unwrap().mensajes, ["✅ copia & más"]);
    assert_eq!(telegram::chats("1:BUENO").unwrap(), [("7".to_string(), "Ana Soporte".to_string()), ("-100".into(), "Sistemas".into())]);
    let e = telegram::enviar("9:SECRETO", "7", "x", &p).unwrap_err().to_string();
    assert!(e.contains("no reconoce el token") && !e.contains("SECRETO"));
}
