//! El servicio por dentro: lo que pide la ventana, los horarios y los reintentos.

mod comun;
use comun::*;
use nucleo::historial::Resultado;
use nucleo::modelo::*;
use nucleo::nube;
use nucleo::nucleo::{ahora, Central};
use nucleo::protocolo::*;
use chrono::Duration;
use std::collections::HashSet;
use std::sync::Arc;

struct Banco {
    t: Temporal,
    c: Arc<Central>,
}

impl Banco {
    fn nuevo() -> Self {
        let t = Temporal::nueva();
        t.escribir("origen/a.txt", "hola");
        let c = Central::abrir(&t.0.join("datos")).unwrap();
        Banco { t, c }
    }

    fn pedir(&self, p: Peticion) -> Respuesta {
        serde_json::from_str(&self.c.atender(&serde_json::to_string(&p).unwrap())).unwrap()
    }

    fn bien(&self, p: Peticion) -> Respuesta {
        match self.pedir(p) {
            Respuesta::Error(e) => panic!("{e}"),
            r => r,
        }
    }

    fn mal(&self, p: Peticion) -> String {
        match self.pedir(p) {
            Respuesta::Error(e) => e,
            r => panic!("debía fallar: {r:?}"),
        }
    }

    fn tarea(&self) -> Tarea {
        Tarea {
            nombre: "Uno".into(), origen: self.t.0.join("origen").to_string_lossy().into(),
            destinos: vec![Destino::Ruta { id: "".into(), ruta: self.t.0.join("disco").to_string_lossy().into(), volumen: None, usuario: "".into(), clave: "red".into() }],
            clave: "secreta".into(), ..Default::default()
        }
    }

    fn config(&self) -> Config {
        match self.bien(Peticion::Config) {
            Respuesta::Config(c) => *c,
            _ => panic!(),
        }
    }

    fn estado(&self) -> EstadoGeneral {
        match self.bien(Peticion::Estado) {
            Respuesta::Estado(e) => *e,
            _ => panic!(),
        }
    }

    fn historial(&self) -> Vec<nucleo::historial::Ejecucion> {
        match self.bien(Peticion::Historial { limite: 100 }) {
            Respuesta::Historial(h) => h,
            _ => panic!(),
        }
    }

    fn esperar(&self, copias: u64) {
        // Holgado: en un servidor lento, sin optimizar, cada copia grande tarda varios segundos.
        for _ in 0..3600 {
            let e = self.estado();
            if e.terminadas >= copias && e.en_curso.is_none() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        panic!("no terminó: {:?}", self.estado());
    }
}

#[test]
fn las_claves_no_salen_ni_quedan_a_la_vista() {
    let b = Banco::nuevo();
    b.bien(Peticion::GuardarTarea(b.tarea()));
    let c = b.config();
    assert_eq!(c.tareas[0].clave, SIN_CAMBIOS);
    let disco = std::fs::read_to_string(b.t.0.join("datos/config.json")).unwrap();
    assert!(!disco.contains("secreta") && disco.contains("dpapi:"));
    // Guardar lo mismo que se recibió no pierde ni cambia la clave.
    let mut t = c.tareas[0].clone();
    t.nombre = "Dos".into();
    b.bien(Peticion::GuardarTarea(t));
    let otra = Central::abrir(&b.t.0.join("datos")).unwrap();
    let Respuesta::Config(e) = otra.responder(Peticion::Config).unwrap() else { panic!() };
    assert_eq!((e.tareas[0].version_clave, e.tareas[0].nombre.as_str()), (0, "Dos"));
    let mut t = c.tareas[0].clone();
    t.clave = "nueva".into();
    b.bien(Peticion::GuardarTarea(t));
    assert_eq!(b.config().tareas[0].version_clave, 1);
    // Exportar no incluye claves, y cargar en el mismo equipo las conserva.
    let Respuesta::Config(x) = b.bien(Peticion::Exportar) else { panic!() };
    assert_eq!(x.tareas[0].clave, "");
    b.bien(Peticion::Cargar(*x));
    assert_eq!(b.config().tareas[0].clave, SIN_CAMBIOS);
}

#[test]
fn no_acepta_tareas_incompletas() {
    let b = Banco::nuevo();
    let caso = |f: &dyn Fn(&mut Tarea)| {
        let mut t = b.tarea();
        f(&mut t);
        b.mal(Peticion::GuardarTarea(t))
    };
    assert!(caso(&|t| t.nombre = " ".into()).contains("nombre"));
    assert!(caso(&|t| t.origen = "".into()).contains("carpeta"));
    assert!(caso(&|t| t.destinos.clear()).contains("destino"));
    assert!(caso(&|t| t.destinos.push(Destino::Nube { id: "".into(), cuenta: "".into(), carpeta: "/".into() })).contains("cuenta"));
    assert!(caso(&|t| t.horario = Horario::Dias { dias: [false; 7], hora: "20:00".into() }).contains("día"));
    assert!(caso(&|t| t.horario = Horario::Dias { dias: [true; 7], hora: "25:00".into() }).contains("hora"));
    assert!(caso(&|t| t.guardar = Guardar { todas: false, diarias: 0, semanales: 0, mensuales: 0 }).contains("cuántas"));
    assert!(caso(&|t| t.clave = "contraseña".into()).contains("sin acentos"));
    let mut con_siete = b.tarea();
    (con_siete.formato, con_siete.clave) = (Formato::SieteZ, "contraseña".into());
    assert!(con_siete.validar().is_ok());
    let o = b.tarea().origen;
    assert!(caso(&|t| t.destinos = vec![Destino::Ruta { id: "".into(), ruta: format!("{o}/"), volumen: None, usuario: "".into(), clave: "".into() }]).contains("misma"));
    b.bien(Peticion::GuardarTarea(b.tarea()));
    assert!(b.mal(Peticion::GuardarTarea(b.tarea())).contains("ese nombre"));
    assert_eq!(b.config().tareas.len(), 1);
    assert!(serde_json::from_str::<Respuesta>(&b.c.atender("esto no es json")).is_ok());
}

#[test]
fn hace_la_copia_a_su_hora_y_una_sola_vez() {
    let b = Banco::nuevo();
    let mut t = b.tarea();
    t.horario = Horario::Horas { cada: 4 };
    b.bien(Peticion::GuardarTarea(t));
    b.c.arrancar();
    let mut d = HashSet::new();
    b.c.revisar(ahora() + Duration::hours(3), &mut d);
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert_eq!(b.estado().terminadas, 0);
    // El equipo estuvo apagado tres días: una sola copia, no dieciocho.
    let luego = ahora() + Duration::days(3);
    b.c.revisar(luego, &mut d);
    b.c.revisar(luego + Duration::seconds(5), &mut d);
    b.esperar(1);
    std::thread::sleep(std::time::Duration::from_millis(200));
    let h = b.historial();
    assert_eq!((h.len(), h[0].resultado), (1, Resultado::Correcta));
    let e = &b.estado().tareas[0];
    assert_eq!(e.resultado, Some(Resultado::Correcta));
    assert!(e.proxima.unwrap() > ahora());
}

#[test]
fn en_pausa_no_copia_y_despues_si() {
    let b = Banco::nuevo();
    let mut t = b.tarea();
    t.horario = Horario::Horas { cada: 1 };
    b.bien(Peticion::GuardarTarea(t));
    b.c.arrancar();
    b.bien(Peticion::Pausar { minutos: 60 * 24 * 10 });
    let mut d = HashSet::new();
    b.c.revisar(ahora() + Duration::days(2), &mut d);
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert_eq!(b.estado().terminadas, 0);
    b.c.revisar(ahora() + Duration::days(11), &mut d);
    b.esperar(1);
    assert!(b.estado().pausa.is_none());
}

#[test]
fn reintenta_solo_lo_que_fallo() {
    let b = Banco::nuevo();
    let estorbo = b.t.escribir("estorbo", "x");
    let mut t = b.tarea();
    t.destinos.push(Destino::Ruta { id: "malo".into(), ruta: estorbo.join("c").to_string_lossy().into(), volumen: None, usuario: "".into(), clave: "".into() });
    b.bien(Peticion::GuardarTarea(t));
    b.c.arrancar();
    let id = b.config().tareas[0].id.clone();
    b.bien(Peticion::Ejecutar(id));
    b.esperar(1);
    assert_eq!(b.historial()[0].resultado, Resultado::Error);
    std::fs::remove_file(estorbo).unwrap();
    b.c.revisar(ahora() + Duration::minutes(16), &mut HashSet::new());
    b.esperar(2);
    let h = b.historial();
    assert_eq!(h[0].resultado, Resultado::Correcta, "{:?}", h[0]);
    assert_eq!(listar(&b.t.0.join("disco")).len(), 1);
}

#[test]
fn repite_la_copia_que_corto_un_apagado() {
    let b = Banco::nuevo();
    b.t.escribir("origen/grande.bin", azar(120_000_000));
    b.bien(Peticion::GuardarTarea(b.tarea()));
    let id = b.config().tareas[0].id.clone();
    b.c.arrancar();
    b.bien(Peticion::Ejecutar(id));
    while b.estado().en_curso.is_none_or(|e| e.hecho == 0) {
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    b.c.apagar();
    assert_eq!(b.historial()[0].resultado, Resultado::Detenida);
    assert!(listar(&b.t.0.join("disco")).is_empty());
    // Vuelve el equipo: sin esperar al próximo turno.
    let c = Central::abrir(&b.t.0.join("datos")).unwrap();
    let b = Banco { t: Temporal(b.t.0.clone()), c };
    b.c.arrancar();
    b.esperar(1);
    assert_eq!(b.historial()[0].resultado, Resultado::Correcta, "{:?}", b.historial()[0]);
    // Y no la vuelve a repetir después.
    let c = Central::abrir(&b.t.0.join("datos")).unwrap();
    c.arrancar();
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!(b.historial().len(), 2);
}

#[test]
fn dos_tareas_a_la_vez_van_en_fila() {
    let b = Banco::nuevo();
    b.t.escribir("origen/grande.bin", azar(40_000_000));
    b.t.escribir("otra/x.txt", "x");
    let mut uno = b.tarea();
    uno.horario = Horario::Horas { cada: 1 };
    let mut dos = Tarea { nombre: "Dos".into(), origen: b.t.0.join("otra").to_string_lossy().into(), ..uno.clone() };
    dos.horario = Horario::Horas { cada: 2 };
    b.bien(Peticion::GuardarTarea(uno));
    b.bien(Peticion::GuardarTarea(dos));
    b.c.arrancar();
    let mut d = HashSet::new();
    b.c.revisar(ahora() + Duration::minutes(61), &mut d);
    while b.estado().en_curso.is_none() {
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    // Llega la hora de la segunda con la primera todavía en marcha: espera, no se pierde.
    b.c.revisar(ahora() + Duration::minutes(121), &mut d);
    let e = b.estado();
    assert_eq!(e.en_curso.unwrap().nombre, "Uno");
    assert!(!e.en_cola.is_empty());
    // A «Uno» le llegó otra vez su turno mientras se copiaba: son tres copias en total.
    b.esperar(3);
    assert!(b.estado().en_cola.is_empty());
    let h = b.historial();
    assert!(h.iter().all(|x| x.resultado == Resultado::Correcta), "{h:?}");
    let cuantas = |n: &str| h.iter().filter(|x| x.nombre == n).count();
    assert_eq!((h.len(), cuantas("Uno"), cuantas("Dos")), (3, 2, 1), "{h:?}");
}

#[test]
fn detener_a_mano_no_la_repite() {
    let b = Banco::nuevo();
    b.t.escribir("origen/grande.bin", azar(120_000_000));
    b.bien(Peticion::GuardarTarea(b.tarea()));
    b.c.arrancar();
    b.bien(Peticion::Ejecutar(b.config().tareas[0].id.clone()));
    while b.estado().en_curso.is_none_or(|e| e.hecho == 0) {
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    b.bien(Peticion::Detener);
    b.esperar(1);
    let c = Central::abrir(&b.t.0.join("datos")).unwrap();
    c.arrancar();
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!(b.historial().len(), 1);
}

#[test]
fn borrar_la_tarea_conserva_las_copias() {
    let b = Banco::nuevo();
    b.bien(Peticion::GuardarTarea(b.tarea()));
    b.c.arrancar();
    let id = b.config().tareas[0].id.clone();
    b.bien(Peticion::Ejecutar(id.clone()));
    b.esperar(1);
    b.bien(Peticion::BorrarTarea(id.clone()));
    assert!(b.config().tareas.is_empty());
    assert_eq!(listar(&b.t.0.join("disco")).len(), 1);
    assert!(b.mal(Peticion::Ejecutar(id)).contains("ya no existe"));
}

#[test]
fn vincula_cuentas_y_avisa_por_telegram() {
    let (base, n) = arrancar();
    nube::usar_servidor(&base);
    let b = Banco::nuevo();
    // Dropbox: código equivocado y después el bueno
    let Respuesta::Vinculo { url, .. } = b.bien(Peticion::IniciarVinculo { servicio: Servicio::Dropbox, app: "clave".into(), secreto: "".into() }) else { panic!() };
    assert!(url.contains("client_id=clave") && url.contains("code_challenge_method=S256"));
    assert!(b.mal(Peticion::CompletarVinculo { codigo: "MAL".into() }).contains("no aceptó"));
    let Respuesta::Cuenta { titular, .. } = b.bien(Peticion::CompletarVinculo { codigo: " BIEN ".into() }) else { panic!() };
    assert_eq!(titular, "ana@empresa.com");
    // Google: primero pendiente
    n.lock().unwrap().google_pendiente = 1;
    let Respuesta::Vinculo { codigo, .. } = b.bien(Peticion::IniciarVinculo { servicio: Servicio::GoogleDrive, app: "x".into(), secreto: "y".into() }) else { panic!() };
    assert_eq!(codigo, "ABCD-1234");
    assert!(matches!(b.bien(Peticion::CompletarVinculo { codigo: "".into() }), Respuesta::Pendiente));
    b.bien(Peticion::CompletarVinculo { codigo: "".into() });
    // Volver a vincular la misma cuenta no la duplica.
    b.bien(Peticion::IniciarVinculo { servicio: Servicio::Dropbox, app: "clave".into(), secreto: "".into() });
    b.bien(Peticion::CompletarVinculo { codigo: "BIEN".into() });
    let c = b.config();
    assert_eq!(c.cuentas.len(), 2);
    assert!(c.cuentas.iter().all(|x| x.permiso == SIN_CAMBIOS));

    b.bien(Peticion::GuardarAjustes { telegram: Telegram { token: "1:BUENO".into(), chat_id: "7".into(), cada_copia: true, ..Default::default() }, ajustes: Default::default() });
    let mut t = b.tarea();
    t.destinos = vec![Destino::Nube { id: "".into(), cuenta: c.cuentas[0].id.clone(), carpeta: "/C".into() }];
    b.bien(Peticion::GuardarTarea(t));
    assert!(b.mal(Peticion::BorrarCuenta(c.cuentas[0].id.clone())).contains("La usa Uno"));
    b.c.arrancar();
    let id = b.config().tareas[0].id.clone();
    b.bien(Peticion::Ejecutar(id.clone()));
    b.esperar(1);
    n.lock().unwrap().sin_espacio = true;
    b.t.escribir("origen/b.txt", "más");
    b.bien(Peticion::Ejecutar(id));
    b.esperar(2);
    std::thread::sleep(std::time::Duration::from_millis(300));
    let m = n.lock().unwrap().mensajes.clone();
    assert!(!m.iter().any(|x| x.contains("Resumen")), "{m:?}");
    b.c.revisar(ahora().date().and_hms_opt(8, 0, 1).unwrap() + Duration::days(1), &mut HashSet::new());
    std::thread::sleep(std::time::Duration::from_millis(300));
    let r = n.lock().unwrap().mensajes.iter().find(|x| x.contains("Resumen")).cloned().unwrap_or_default();
    assert!(r.contains("⚠️ Uno: No queda espacio en Dropbox"), "{r}");
    assert!(m.iter().any(|x| x.starts_with("✅ Uno: copia correcta")), "{m:?}");
    assert!(m.iter().any(|x| x.starts_with("❌ Uno no se copió. No queda espacio en Dropbox. Se reintentará")), "{m:?}");
}
