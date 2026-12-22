//! Copias completas: comprimir, reutilizar, verificar, llevar a los destinos y limpiar.

mod comun;
use comun::*;
use nucleo::config::EstadoTarea;
use nucleo::historial::Resultado;
use nucleo::modelo::*;
use nucleo::motor::{ejecutar, Salida, Trabajo};
use nucleo::nube::Limite;
use nucleo::progreso::Progreso;
use chrono::{Duration, NaiveDate, NaiveDateTime};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

struct Banco {
    t: Temporal,
    config: Config,
    estado: EstadoTarea,
    ahora: NaiveDateTime,
}

impl Banco {
    fn nuevo(formato: Formato, clave: &str) -> Self {
        let t = Temporal::nueva();
        t.escribir("origen/informe.txt", "hola ".repeat(5000));
        t.escribir("origen/Año 2026/balance ñandú.csv", "1;2;3\n".repeat(20_000));
        t.escribir("origen/Año 2026/foto.jpg", azar(300_000));
        t.escribir("origen/vacio.dat", "");
        t.escribir("origen/~$informe.docx", "basura");
        t.escribir("origen/x.TMP", "basura");
        std::fs::create_dir_all(t.0.join("origen/carpeta vacía")).unwrap();
        let tarea = Tarea {
            id: "t1".into(), nombre: "Contabilidad".into(), origen: t.0.join("origen").to_string_lossy().into(), formato, clave: clave.into(),
            destinos: vec![ruta("d1", &t.0.join("disco"))], guardar: Guardar { todas: true, ..Default::default() }, ..Default::default()
        };
        Banco { t, config: Config { tareas: vec![tarea], ..Default::default() }, estado: Default::default(),
                ahora: NaiveDate::from_ymd_opt(2026, 12, 1).unwrap().and_hms_opt(20, 0, 0).unwrap() }
    }

    fn tarea(&mut self) -> &mut Tarea {
        &mut self.config.tareas[0]
    }

    fn copiar_con(&mut self, solo: Option<Vec<String>>, p: &Progreso) -> Salida {
        self.ahora += Duration::days(1);
        let t = Trabajo { config: &self.config, tarea: &self.config.tareas[0], solo, tolerar_faltantes: false, temporal: self.t.0.join("temporal"),
                          manifiesto: self.t.0.join("m.json"), ahora: self.ahora, limite: Limite::nuevo(None) };
        ejecutar(&t, &mut self.estado, p)
    }

    fn copiar(&mut self) -> Salida {
        self.copiar_con(None, &Progreso::de_prueba())
    }

    /// Copia que debe salir bien, y cuyo contenido debe ser igual al origen.
    fn copiar_bien(&mut self) -> nucleo::historial::Ejecucion {
        let s = self.copiar();
        assert_eq!(s.ejecucion.resultado, Resultado::Correcta, "{:?}", s.ejecucion);
        let archivo = self.t.0.join("disco").join(&s.ejecucion.archivo);
        assert_eq!(contenido(&archivo, &self.config.tareas[0].clave), origen(&self.t.0.join("origen")));
        assert!(listar(&self.t.0.join("temporal")).is_empty(), "quedaron temporales");
        s.ejecucion
    }
}

fn ruta(id: &str, p: &Path) -> Destino {
    Destino::Ruta { id: id.into(), ruta: p.to_string_lossy().into(), volumen: None, usuario: String::new(), clave: String::new() }
}

/// Lo que debería haber en la copia.
fn origen(p: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut v = BTreeMap::new();
    let mut pila = vec![p.to_path_buf()];
    while let Some(d) = pila.pop() {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            let r = e.path();
            let n = e.file_name().to_string_lossy().to_lowercase();
            if r.is_dir() {
                pila.push(r);
            } else if !n.ends_with(".tmp") && !n.starts_with("~$") {
                v.insert(r.strip_prefix(p).unwrap().to_string_lossy().replace('\\', "/"), std::fs::read(&r).unwrap());
            }
        }
    }
    v
}

fn contenido(archivo: &Path, clave: &str) -> BTreeMap<String, Vec<u8>> {
    if archivo.extension().unwrap() == "zip" {
        let mut z = zip::ZipArchive::new(std::fs::File::open(archivo).unwrap()).unwrap();
        let mut v = BTreeMap::new();
        for i in 0..z.len() {
            let mut f = if clave.is_empty() { z.by_index(i) } else { z.by_index_decrypt(i, clave.as_bytes()) }.unwrap();
            if !f.is_dir() {
                let mut b = vec![];
                f.read_to_end(&mut b).unwrap();
                v.insert(f.name().unwrap().to_string(), b);
            }
        }
        return v;
    }
    let d = Temporal::nueva();
    con_7z(&["x", "-y", &format!("-p{clave}"), &format!("-o{}", d.0.display()), &archivo.to_string_lossy()]);
    origen(&d.0)
}

fn siete() -> Option<PathBuf> {
    nucleo::externo::programa(Formato::SieteZ).ok()
}

fn con_7z(args: &[&str]) -> String {
    let s = std::process::Command::new(siete().unwrap()).args(args).output().unwrap();
    assert!(s.status.success(), "{}", String::from_utf8_lossy(&s.stdout));
    String::from_utf8_lossy(&s.stdout).into_owned()
}

fn cambiar_origen(b: &Banco) {
    b.t.escribir("origen/informe.txt", "otra cosa ".repeat(4000));
    b.t.escribir("origen/nuevo.txt", "nuevo");
    std::fs::remove_file(b.t.0.join("origen/vacio.dat")).unwrap();
}

#[test]
fn zip_reutiliza_lo_que_no_cambio() {
    let mut b = Banco::nuevo(Formato::Zip, "");
    let e = b.copiar_bien();
    assert_eq!((e.nuevos, e.reutilizados), (4, 0));
    cambiar_origen(&b);
    let e = b.copiar_bien();
    assert_eq!((e.nuevos, e.reutilizados), (2, 2));
    let e = b.copiar_bien();
    assert_eq!((e.nuevos, e.reutilizados), (0, 4));
    assert_eq!(listar(&b.t.0.join("disco")).len(), 3);
}

#[test]
fn zip_con_clave_reutiliza_y_7zip_lo_abre() {
    let mut b = Banco::nuevo(Formato::Zip, "clave larga & 123");
    b.copiar_bien();
    cambiar_origen(&b);
    let e = b.copiar_bien();
    assert_eq!((e.nuevos, e.reutilizados), (2, 2));
    if siete().is_some() {
        // Otro programa, escrito por otros, debe poder abrirlo.
        let archivo = b.t.0.join("disco").join(&e.archivo);
        con_7z(&["t", "-pclave larga & 123", &archivo.to_string_lossy()]);
        let mala = std::process::Command::new(siete().unwrap()).args(["t", "-pmala"]).arg(&archivo).output().unwrap();
        assert!(!mala.status.success());
    }
}

#[test]
fn cambiar_la_clave_comprime_todo_de_nuevo() {
    let mut b = Banco::nuevo(Formato::Zip, "primera");
    b.copiar_bien();
    b.tarea().clave = "segunda".into();
    b.tarea().version_clave += 1;
    let e = b.copiar_bien();
    assert_eq!(e.reutilizados, 0);
}

#[test]
fn modo_todo_no_usa_la_anterior() {
    let mut b = Banco::nuevo(Formato::Zip, "");
    b.tarea().modo = Modo::Todo;
    b.copiar_bien();
    assert_eq!(b.copiar_bien().reutilizados, 0);
}

#[test]
fn si_la_anterior_esta_danada_empieza_de_cero() {
    let mut b = Banco::nuevo(Formato::Zip, "");
    let e = b.copiar_bien();
    let archivo = b.t.0.join("disco").join(&e.archivo);
    let mut d = std::fs::read(&archivo).unwrap();
    // Un disco que falla: cambian bytes en medio de los datos, sin cambiar el tamaño.
    for x in &mut d[100_000..100_050] {
        *x ^= 0xFF;
    }
    std::fs::write(&archivo, d).unwrap();
    let e = b.copiar_bien();
    assert_eq!((e.nuevos, e.reutilizados), (4, 0));
}

#[test]
fn si_falta_la_anterior_comprime_todo() {
    let mut b = Banco::nuevo(Formato::Zip, "");
    let e = b.copiar_bien();
    std::fs::remove_file(b.t.0.join("disco").join(e.archivo)).unwrap();
    assert_eq!(b.copiar_bien().reutilizados, 0);
}

#[test]
fn siete_z_con_clave_y_actualizacion() {
    if siete().is_none() {
        return;
    }
    for clave in ["", "clave de prueba ñ 1"] {
        let mut b = Banco::nuevo(Formato::SieteZ, clave);
        b.copiar_bien();
        cambiar_origen(&b);
        let e = b.copiar_bien();
        let archivo = b.t.0.join("disco").join(&e.archivo);
        if !clave.is_empty() {
            let s = std::process::Command::new(siete().unwrap()).args(["l", "-pmala"]).arg(&archivo).output().unwrap();
            assert!(!s.status.success() && !String::from_utf8_lossy(&s.stdout).contains("informe"), "los nombres deben ir cifrados");
        }
    }
}

/// Necesita el programa de RAR: CARONTE_RAR=/ruta/rar cargo test
#[test]
fn rar_con_clave_y_actualizacion() {
    let Some(rar) = std::env::var_os("CARONTE_RAR") else { return };
    for clave in ["", "clave de prueba 1"] {
        let mut b = Banco::nuevo(Formato::Rar, clave);
        for vuelta in 0..2 {
            if vuelta == 1 {
                cambiar_origen(&b);
            }
            let s = b.copiar();
            assert_eq!(s.ejecucion.resultado, Resultado::Correcta, "{:?}", s.ejecucion);
            let d = Temporal::nueva();
            let r = std::process::Command::new(&rar).args(["x", "-y", &format!("-p{}", if clave.is_empty() { "-" } else { clave })])
                .env("LC_ALL", "C.UTF-8").arg(b.t.0.join("disco").join(&s.ejecucion.archivo)).arg(format!("{}/", d.0.display())).output().unwrap();
            assert!(r.status.success());
            assert_eq!(origen(&d.0), origen(&b.t.0.join("origen")));
        }
    }
}

#[test]
fn origen_vacio_o_inexistente_es_un_error_y_no_borra_nada() {
    let mut b = Banco::nuevo(Formato::Zip, "");
    b.tarea().guardar = Guardar { todas: false, diarias: 1, semanales: 0, mensuales: 0 };
    b.copiar_bien();
    std::fs::rename(b.t.0.join("origen"), b.t.0.join("otro")).unwrap();
    assert_eq!(b.copiar().ejecucion.resultado, Resultado::Error);
    std::fs::create_dir(b.t.0.join("origen")).unwrap();
    let s = b.copiar();
    assert_eq!(s.ejecucion.resultado, Resultado::Error);
    assert_eq!(s.fallaron, ["d1"]);
    assert_eq!(listar(&b.t.0.join("disco")).len(), 1);
}

#[test]
fn limpia_solo_sus_copias_viejas() {
    let mut b = Banco::nuevo(Formato::Zip, "");
    b.tarea().guardar = Guardar { todas: false, diarias: 2, semanales: 0, mensuales: 0 };
    b.t.escribir("disco/Contabilidad_a mano.zip", "de otra persona");
    for _ in 0..4 {
        b.copiar_bien();
    }
    let quedan = listar(&b.t.0.join("disco"));
    assert_eq!(quedan, ["Contabilidad_2026-12-04_20-00-00.zip", "Contabilidad_2026-12-05_20-00-00.zip", "Contabilidad_a mano.zip"]);
    assert_eq!(b.estado.copias.len(), 2);
}

#[test]
fn un_destino_que_falla_no_detiene_a_los_demas() {
    let mut b = Banco::nuevo(Formato::Zip, "");
    let estorbo = b.t.escribir("estorbo", "soy un archivo, no una carpeta");
    b.tarea().destinos.insert(0, ruta("malo", &estorbo.join("dentro")));
    let s = b.copiar();
    assert_eq!(s.ejecucion.resultado, Resultado::Error);
    assert_eq!(s.fallaron, ["malo"]);
    assert_eq!(listar(&b.t.0.join("disco")).len(), 1);
    // El reintento solo va al que falló.
    std::fs::remove_file(&estorbo).unwrap();
    let s = b.copiar_con(Some(vec!["malo".into()]), &Progreso::de_prueba());
    assert_eq!(s.ejecucion.resultado, Resultado::Correcta, "{:?}", s.ejecucion);
    assert_eq!(listar(&b.t.0.join("disco")).len(), 1);
    assert_eq!(listar(&estorbo.join("dentro")).len(), 1);
}

#[test]
fn destino_dentro_del_origen_no_se_copia_a_si_mismo() {
    let mut b = Banco::nuevo(Formato::Zip, "");
    let dentro = b.t.0.join("origen/respaldos");
    b.tarea().destinos = vec![ruta("d1", &dentro)];
    b.copiar();
    let s = b.copiar();
    assert_eq!(s.ejecucion.resultado, Resultado::Correcta);
    assert!(contenido(&dentro.join(&s.ejecucion.archivo), "").keys().all(|k| !k.starts_with("respaldos")));
}

#[test]
fn detener_no_deja_nada_a_medias() {
    let mut b = Banco::nuevo(Formato::Zip, "");
    let detener = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let s = b.copiar_con(None, &Progreso::nuevo(Default::default(), detener));
    assert_eq!(s.ejecucion.resultado, Resultado::Detenida);
    assert!(listar(&b.t.0.join("disco")).is_empty() && listar(&b.t.0.join("temporal")).is_empty());
    assert!(s.fallaron.is_empty(), "si la detuvo el usuario, no se reintenta");
    b.copiar_bien();
}

#[test]
#[cfg(unix)]
fn los_enlaces_no_se_siguen() {
    let mut b = Banco::nuevo(Formato::Zip, "");
    std::os::unix::fs::symlink(b.t.0.join("origen"), b.t.0.join("origen/bucle")).unwrap();
    let s = b.copiar();
    assert_eq!(s.ejecucion.resultado, Resultado::ConAvisos);
    assert!(s.ejecucion.avisos[0].contains("bucle"));
}

#[test]
#[cfg(unix)]
fn disco_externo_que_falta() {
    use nucleo::plataforma::DISCOS;
    let mut b = Banco::nuevo(Formato::Zip, "");
    let v = Volumen { serie: 0xABCD, etiqueta: "Disco B".into(), externo: true };
    let externo = b.t.0.join("externo");
    let Destino::Ruta { .. } = &b.config.tareas[0].destinos[0] else { unreachable!() };
    b.tarea().destinos.push(Destino::Ruta { id: "ext".into(), ruta: externo.to_string_lossy().into(), volumen: Some(v.clone()), usuario: "".into(), clave: "".into() });
    let s = b.copiar();
    assert_eq!((s.ejecucion.resultado, s.ejecucion.mensaje.as_str()), (Resultado::EsperaDisco, "Conecte Disco B"));
    assert_eq!(s.faltan, ["ext"]);
    assert_eq!(listar(&b.t.0.join("disco")).len(), 1, "el otro destino sí recibe la copia");
    DISCOS.lock().unwrap().push((externo.to_string_lossy().into(), v));
    let s = b.copiar_con(Some(s.faltan), &Progreso::de_prueba());
    assert_eq!(s.ejecucion.resultado, Resultado::Correcta);
    assert_eq!(s.ejecucion.reutilizados, 4, "aprovecha la copia que está en el otro destino");
    assert_eq!(listar(&externo).len(), 1);
}

#[test]
fn miles_de_archivos() {
    // 3000 archivos pequeños: el índice del ZIP y el del programa deben coincidir.
    let mut b = Banco::nuevo(Formato::Zip, "");
    for i in 0..3000 {
        b.t.escribir(&format!("origen/muchos/{}/f{i}.txt", i % 50), format!("contenido {i}"));
    }
    assert_eq!(b.copiar_bien().nuevos, 3004);
    b.t.escribir("origen/muchos/7/f7.txt", "distinto contenido");
    let e = b.copiar_bien();
    assert_eq!((e.nuevos, e.reutilizados), (1, 3003));
}
