//! El servicio por dentro: guarda la configuración, decide qué copia toca y atiende a la ventana.

use crate::config::{self, Estado, EstadoTarea, Reintento, Ultima};
use crate::error::{error, Contexto, Fallo, R};
use crate::historial::{self, Ejecucion, Resultado};
use crate::modelo::*;
use crate::motor::{self, Trabajo};
use crate::nube::{self, Drive, Dropbox, Limite};
use crate::plataforma;
use crate::programador::{siguiente, vencida};
use crate::progreso::{EnCurso, Progreso};
use crate::protocolo::*;
use crate::{externo, importar, telegram, texto};
use chrono::{Datelike, Duration, Local, NaiveDateTime, NaiveTime, Timelike};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};

const REINTENTOS: u32 = 3;
const MINUTOS_REINTENTO: i64 = 15;
/// Si una copia se corta más veces seguidas, espera al turno normal: quizá es ella la que tumba el equipo.
const CORTES: u32 = 3;

#[derive(Debug, Clone, PartialEq)]
struct Pedido {
    tarea: String,
    solo: Option<Vec<String>>,
    tolerar: bool,
    /// 0 = no es un reintento.
    reintento: u32,
}

struct Datos {
    config: Config,
    estado: Estado,
}

enum Vinculo {
    Dropbox { app: String, secreto: String, verificador: String },
    Google { app: String, secreto: String, dispositivo: String },
}

pub struct Central {
    carpeta: PathBuf,
    datos: Mutex<Datos>,
    cola: Mutex<VecDeque<Pedido>>,
    hay_trabajo: Condvar,
    en_curso: Mutex<Option<Progreso>>,
    detener: Arc<AtomicBool>,
    apagando: AtomicBool,
    terminadas: AtomicU64,
    revision: AtomicU64,
    vinculo: Mutex<Option<Vinculo>>,
}

pub fn ahora() -> NaiveDateTime {
    Local::now().naive_local().with_nanosecond(0).unwrap()
}

impl Central {
    pub fn abrir(carpeta: &Path) -> R<Arc<Self>> {
        std::fs::create_dir_all(carpeta.join("manifiestos")).con(|| format!("No se puede usar {}", carpeta.display()))?;
        let config = config::leer_config(&carpeta.join("config.json"))?;
        let mut estado = config::leer_estado(&carpeta.join("estado.json"));
        // Copias que un apagado o un corte de luz dejó a medias: se repiten al volver.
        for t in config.tareas.iter() {
            if let Some(e) = estado.tareas.get_mut(&t.id).filter(|e| (1..=CORTES).contains(&e.cortadas) && e.reintento.is_none()) {
                log::info!("{}: la última copia quedó a medias; se repite.", t.nombre);
                e.reintento = Some(Reintento { cuando: ahora(), numero: 0, destinos: t.destinos.iter().map(|d| d.id().to_string()).collect() });
            }
        }
        let c = Central {
            carpeta: carpeta.into(),
            datos: Mutex::new(Datos { config, estado }),
            cola: Default::default(),
            hay_trabajo: Condvar::new(),
            en_curso: Mutex::new(None),
            detener: Arc::default(),
            apagando: AtomicBool::new(false),
            terminadas: AtomicU64::new(0),
            revision: AtomicU64::new(1),
            vinculo: Mutex::new(None),
        };
        c.limpiar_temporales();
        Ok(Arc::new(c))
    }

    /// Arranca los hilos que trabajan. No bloquea.
    pub fn arrancar(self: &Arc<Self>) {
        let yo = self.clone();
        std::thread::spawn(move || yo.trabajar());
        let yo = self.clone();
        std::thread::spawn(move || {
            let mut discos: HashSet<u32> = yo.discos_conectados();
            while !yo.apagando.load(Ordering::Relaxed) {
                yo.revisar(ahora(), &mut discos);
                std::thread::sleep(std::time::Duration::from_secs(5));
            }
        });
    }

    /// Detiene la copia en curso y espera un momento a que cierre sus archivos.
    pub fn apagar(&self) {
        self.apagando.store(true, Ordering::Relaxed);
        self.detener.store(true, Ordering::Relaxed);
        self.hay_trabajo.notify_all();
        for _ in 0..100 {
            if self.en_curso.lock().unwrap().is_none() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }

    fn temporal(&self, c: &Config) -> PathBuf {
        let t = c.ajustes.carpeta_temporal.trim();
        if t.is_empty() { self.carpeta.join("temporal") } else { t.into() }
    }

    /// Restos de una copia cortada por un apagón.
    fn limpiar_temporales(&self) {
        let d = self.datos.lock().unwrap();
        let bases: HashSet<PathBuf> = d.config.tareas.iter().map(|t| motor::base(&self.temporal(&d.config), t)).collect();
        // Solo en la carpeta propia: en una elegida por el usuario puede haber otras cosas.
        for e in std::fs::read_dir(self.carpeta.join("temporal")).into_iter().flatten().flatten() {
            if !bases.contains(&e.path()) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }

    fn guardar_estado(&self, d: &Datos) {
        if let Err(e) = config::guardar_estado(&self.carpeta.join("estado.json"), &d.estado) {
            log::error!("No se pudo guardar el estado: {e}");
        }
    }

    fn guardar_config(&self, d: &Datos) -> R<()> {
        config::guardar_config(&self.carpeta.join("config.json"), &d.config)?;
        self.revision.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    // --- Programador ---

    fn discos_conectados(&self) -> HashSet<u32> {
        let series: HashSet<u32> = self.datos.lock().unwrap().config.tareas.iter().flat_map(|t| &t.destinos)
            .filter_map(|d| if let Destino::Ruta { volumen: Some(v), .. } = d { Some(v.serie) } else { None })
            .filter(|s| *s != 0).collect();
        series.into_iter().filter(|s| plataforma::raiz_de_serie(*s).is_some()).collect()
    }

    /// Una vuelta del programador. `discos` son los que estaban conectados en la vuelta anterior.
    pub fn revisar(&self, ahora: NaiveDateTime, discos: &mut HashSet<u32>) {
        let conectados = self.discos_conectados();
        let nuevos: HashSet<u32> = conectados.difference(discos).copied().collect();
        *discos = conectados.clone();
        let mut pedidos = vec![];
        let mut avisos = vec![];
        {
            let mut g = self.datos.lock().unwrap();
            let d = &mut *g;
            if d.estado.pausa.is_some_and(|p| p <= ahora) {
                d.estado.pausa = None;
                self.guardar_estado(d);
            }
            let pausado = d.estado.pausa.is_some();
            let mut cambio = false;
            for t in d.config.tareas.iter().filter(|t| t.activa) {
                let e = d.estado.tareas.entry(t.id.clone()).or_default();
                let referencia = *e.referencia.get_or_insert_with(|| { cambio = true; ahora });
                let serie = |id: &str| t.destinos.iter().find(|x| x.id() == id)
                    .and_then(|x| if let Destino::Ruta { volumen: Some(v), .. } = x { Some(v.serie) } else { None });
                if !pausado {
                    if vencida(&t.horario, referencia, ahora) {
                        pedidos.push(Pedido { tarea: t.id.clone(), solo: None, tolerar: false, reintento: 0 });
                        // La referencia avanza ya: si el equipo se apaga a mitad, no se repite sin fin.
                        e.referencia = Some(ahora);
                        cambio = true;
                    } else if t.horario == Horario::Disco && t.destinos.iter().any(|x| serie(x.id()).is_some_and(|s| nuevos.contains(&s))) {
                        pedidos.push(Pedido { tarea: t.id.clone(), solo: None, tolerar: true, reintento: 0 });
                    } else if e.faltan.iter().any(|id| serie(id).is_some_and(|s| conectados.contains(&s))) {
                        let listos: Vec<_> = e.faltan.iter().filter(|id| serie(id).is_some_and(|s| conectados.contains(&s))).cloned().collect();
                        e.faltan.retain(|x| !listos.contains(x));
                        cambio = true;
                        pedidos.push(Pedido { tarea: t.id.clone(), solo: Some(listos), tolerar: false, reintento: 0 });
                    } else if let Some(r) = e.reintento.clone().filter(|r| r.cuando <= ahora) {
                        e.reintento = None;
                        cambio = true;
                        pedidos.push(Pedido { tarea: t.id.clone(), solo: Some(r.destinos), tolerar: false, reintento: r.numero });
                    }
                }
                // Atrasada: pasaron dos turnos enteros sin una copia correcta.
                let desde = e.ultima_correcta.unwrap_or(referencia);
                let tarde = siguiente(&t.horario, desde).and_then(|f| siguiente(&t.horario, f)).is_some_and(|f| f + Duration::hours(1) < ahora);
                if tarde && !e.atraso_avisado {
                    e.atraso_avisado = true;
                    cambio = true;
                    avisos.push(format!("⏰ {} está atrasada. Última copia correcta: {}.", t.nombre,
                                        e.ultima_correcta.map_or("ninguna".into(), |f| texto::fecha(f, ahora))));
                }
            }
            if cambio {
                self.guardar_estado(d);
            }
        }
        for p in pedidos {
            self.encolar(p);
        }
        let tg = self.datos.lock().unwrap().config.telegram.clone();
        if tg.atrasos {
            avisos.into_iter().for_each(|a| self.telegram(a));
        }
        self.resumen_diario(ahora);
    }

    fn resumen_diario(&self, ahora: NaiveDateTime) {
        let mensaje = {
            let mut g = self.datos.lock().unwrap();
            let d = &mut *g;
            if !d.config.telegram.listo() || !d.config.telegram.resumen_diario || d.config.tareas.is_empty()
                || ahora.time() < NaiveTime::from_hms_opt(8, 0, 0).unwrap() || d.estado.resumen == Some(ahora.date()) {
                return;
            }
            d.estado.resumen = Some(ahora.date());
            self.guardar_estado(d);
            let mut m = "📋 Resumen de copias".to_string();
            for t in d.config.tareas.iter().filter(|t| t.activa) {
                let e = d.estado.tareas.get(&t.id).cloned().unwrap_or_default();
                m += &match e.ultima {
                    None => format!("\n• {}: todavía sin copias", t.nombre),
                    Some(u) if u.resultado.copio() => format!("\n✅ {}: {}", t.nombre, texto::fecha(u.fecha, ahora)),
                    Some(u) => format!("\n⚠️ {}: {} ({})", t.nombre, u.mensaje, texto::fecha(u.fecha, ahora)),
                };
            }
            m
        };
        self.telegram(mensaje);
    }

    fn encolar(&self, p: Pedido) {
        let mut c = self.cola.lock().unwrap();
        if !c.iter().any(|x| x.tarea == p.tarea && (x.solo.is_none() || x.solo == p.solo)) {
            c.push_back(p);
        }
        self.hay_trabajo.notify_all();
    }

    // --- Trabajo ---

    fn trabajar(&self) {
        loop {
            let pedido = {
                let mut c = self.cola.lock().unwrap();
                loop {
                    if self.apagando.load(Ordering::Relaxed) {
                        return;
                    }
                    match c.pop_front() {
                        Some(p) => break p,
                        None => c = self.hay_trabajo.wait(c).unwrap(),
                    }
                }
            };
            self.hacer(pedido);
        }
    }

    fn hacer(&self, pedido: Pedido) {
        let ahora = ahora();
        let (config, mut estado) = {
            let mut d = self.datos.lock().unwrap();
            if d.config.tarea(&pedido.tarea).is_none() {
                return;
            }
            let e = d.estado.tareas.entry(pedido.tarea.clone()).or_default();
            e.cortadas += 1;
            let e = e.clone();
            self.guardar_estado(&d);
            (d.config.clone(), e)
        };
        let Some(tarea) = config.tarea(&pedido.tarea) else { return };
        self.detener.store(self.apagando.load(Ordering::Relaxed), Ordering::Relaxed);
        let p = Progreso::nuevo(EnCurso {
            tarea: tarea.id.clone(), nombre: tarea.nombre.clone(), origen: tarea.origen.clone(), destinos: destinos_texto(tarea, &config),
            inicio: ahora.format("%Y-%m-%dT%H:%M:%S").to_string(), ..Default::default()
        }, self.detener.clone());
        *self.en_curso.lock().unwrap() = Some(p.clone());
        log::info!("{}: empieza la copia", tarea.nombre);
        let oficina = ahora.weekday().num_days_from_monday() < 5 && (8..18).contains(&ahora.hour());
        let trabajo = Trabajo {
            config: &config, tarea, solo: pedido.solo.clone(), tolerar_faltantes: pedido.tolerar, temporal: self.temporal(&config),
            manifiesto: self.manifiesto(&tarea.id), ahora,
            limite: Limite::nuevo((config.ajustes.limitar_subida && oficina).then_some(config.ajustes.limite_mbps)),
        };
        // Un error de programación en una copia no debe tumbar el servicio.
        let salida = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| motor::ejecutar(&trabajo, &mut estado, &p)))
            .unwrap_or_else(|_| motor::Salida {
                ejecucion: Ejecucion {
                    tarea: tarea.id.clone(), nombre: tarea.nombre.clone(), inicio: ahora.format("%Y-%m-%dT%H:%M:%S").to_string(),
                    resultado: Resultado::Error, mensaje: "Error interno; vea el registro".into(), ..Default::default()
                },
                faltan: vec![], fallaron: vec![],
            });
        let mut e = salida.ejecucion;
        let apagado = e.resultado == Resultado::Detenida && self.apagando.load(Ordering::Relaxed);
        if apagado {
            e.mensaje = "Se cortó porque se apagó el equipo o el servicio; se repite al volver".into();
        } else {
            estado.cortadas = 0;
        }
        log::info!("{}: {:?} en {}. {}", e.nombre, e.resultado, texto::duracion(e.segundos), e.mensaje);
        e.avisos.iter().for_each(|a| log::warn!("{}: {a}", e.nombre));

        estado.ultima = Some(Ultima { fecha: ahora, resultado: e.resultado, mensaje: e.mensaje.clone() });
        estado.faltan = salida.faltan;
        estado.reintento = None;
        if e.resultado.copio() {
            estado.ultima_correcta = Some(ahora);
            estado.atraso_avisado = false;
        } else if e.resultado == Resultado::Error && !salida.fallaron.is_empty() && pedido.reintento < REINTENTOS {
            estado.reintento = Some(Reintento {
                cuando: crate::nucleo::ahora() + Duration::minutes(MINUTOS_REINTENTO), numero: pedido.reintento + 1, destinos: salida.fallaron,
            });
        }
        {
            let mut d = self.datos.lock().unwrap();
            // La tarea pudo cambiar o borrarse mientras se copiaba.
            if d.config.tarea(&pedido.tarea).is_some() {
                let actual = d.estado.tareas.entry(pedido.tarea.clone()).or_default();
                estado.referencia = actual.referencia.max(estado.referencia);
                *actual = estado;
            }
            self.guardar_estado(&d);
        }
        if let Err(x) = historial::anotar(&self.carpeta.join("historial.jsonl"), &e) {
            log::error!("No se pudo guardar el historial: {x}");
        }
        *self.en_curso.lock().unwrap() = None;
        self.terminadas.fetch_add(1, Ordering::Relaxed);
        self.avisar(&e, pedido.reintento, &config.telegram);
    }

    fn manifiesto(&self, id: &str) -> PathBuf {
        self.carpeta.join("manifiestos").join(format!("{id}.json"))
    }

    fn avisar(&self, e: &Ejecucion, reintento: u32, t: &Telegram) {
        let m = match e.resultado {
            Resultado::Correcta if t.cada_copia => format!("✅ {}: copia correcta. {} en {}.", e.nombre, texto::tamano(e.tamano), texto::duracion(e.segundos)),
            // Los avisos dicen que falta algo en la copia: se tratan como errores.
            Resultado::ConAvisos if t.errores || t.cada_copia => {
                let resto = e.avisos.len().saturating_sub(5);
                format!("⚠️ {}: copia hecha, con avisos.\n{}{}", e.nombre, e.avisos.iter().take(5).cloned().collect::<Vec<_>>().join("\n"),
                        if resto > 0 { format!("\ny {resto} más") } else { String::new() })
            }
            // Solo el primer fallo y el último: los intermedios serían ruido.
            Resultado::Error if t.errores && (reintento == 0 || reintento >= REINTENTOS) => format!("❌ {} no se copió. {}.{}", e.nombre, e.mensaje.trim_end_matches('.'),
                if reintento == 0 { format!(" Se reintentará en {MINUTOS_REINTENTO} minutos.") } else { " Ya no se reintentará hasta el próximo turno.".into() }),
            Resultado::EsperaDisco if t.disco => format!("🔌 {}: {} para completar la copia.", e.nombre, e.mensaje),
            _ => return,
        };
        self.telegram(m);
    }

    /// Envía sin demorar las copias; un fallo solo queda en el registro.
    fn telegram(&self, mensaje: String) {
        let t = self.datos.lock().unwrap().config.telegram.clone();
        if !t.listo() {
            return;
        }
        let equipo = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "CaronteSync".into());
        std::thread::spawn(move || {
            if let Err(e) = telegram::enviar(&t.token, &t.chat_id, &format!("{mensaje}\n({equipo})"), &Progreso::de_prueba()) {
                log::error!("Telegram: {e}");
            }
        });
    }

    // --- Ventana ---

    /// Atiende una línea de JSON. Nunca falla: los errores también son respuestas.
    pub fn atender(&self, linea: &str) -> String {
        let r = serde_json::from_str::<Peticion>(linea).map_err(Fallo::from).and_then(|p| self.responder(p))
            .unwrap_or_else(|e| Respuesta::Error(e.to_string()));
        serde_json::to_string(&r).unwrap_or_else(|e| format!("{{\"Error\":\"{e}\"}}"))
    }

    pub fn responder(&self, p: Peticion) -> R<Respuesta> {
        Ok(match p {
            Peticion::Estado => Respuesta::Estado(Box::new(self.estado_general())),
            Peticion::Config => Respuesta::Config(Box::new(config::ocultar(&self.datos.lock().unwrap().config))),
            Peticion::GuardarTarea(t) => {
                self.guardar_tarea(t)?;
                Respuesta::Hecho
            }
            Peticion::BorrarTarea(id) => {
                let mut d = self.datos.lock().unwrap();
                if let Some(t) = d.config.tarea(&id) {
                    let _ = std::fs::remove_file(motor::base(&self.temporal(&d.config), t));
                }
                let antes = d.config.clone();
                d.config.tareas.retain(|t| t.id != id);
                self.guardar_o_volver(&mut d, antes)?;
                d.estado.tareas.remove(&id);
                self.guardar_estado(&d);
                let _ = std::fs::remove_file(self.manifiesto(&id));
                Respuesta::Hecho
            }
            Peticion::ActivarTarea { id, activa } => {
                let mut d = self.datos.lock().unwrap();
                let antes = d.config.clone();
                let Some(t) = d.config.tareas.iter_mut().find(|t| t.id == id) else { return error("La tarea ya no existe") };
                t.activa = activa;
                self.guardar_o_volver(&mut d, antes)?;
                let e = d.estado.tareas.entry(id).or_default();
                e.referencia = Some(ahora());
                e.reintento = None;
                self.guardar_estado(&d);
                Respuesta::Hecho
            }
            Peticion::GuardarAjustes { mut telegram, ajustes } => {
                let mut d = self.datos.lock().unwrap();
                let antes = d.config.clone();
                if telegram.token == SIN_CAMBIOS {
                    telegram.token = d.config.telegram.token.clone();
                }
                if ajustes.limitar_subida && ajustes.limite_mbps == 0 {
                    return error("El límite de subida debe ser de al menos 1 Mbps.");
                }
                let recien = telegram.listo() && !d.config.telegram.listo();
                d.config.telegram = telegram;
                d.config.ajustes = ajustes;
                self.guardar_o_volver(&mut d, antes)?;
                if recien {
                    // El primer resumen, mañana: hoy todavía no hay nada que contar.
                    d.estado.resumen = Some(ahora().date());
                    self.guardar_estado(&d);
                }
                Respuesta::Hecho
            }
            Peticion::Ejecutar(id) => {
                if self.datos.lock().unwrap().config.tarea(&id).is_none() {
                    return error("La tarea ya no existe");
                }
                self.encolar(Pedido { tarea: id, solo: None, tolerar: false, reintento: 0 });
                Respuesta::Hecho
            }
            Peticion::Detener => {
                self.detener.store(true, Ordering::Relaxed);
                Respuesta::Hecho
            }
            Peticion::Pausar { minutos } => {
                let mut d = self.datos.lock().unwrap();
                d.estado.pausa = (minutos > 0).then(|| ahora() + Duration::minutes(minutos as i64));
                self.guardar_estado(&d);
                Respuesta::Hecho
            }
            Peticion::Historial { limite } => Respuesta::Historial(historial::leer(&self.carpeta.join("historial.jsonl"), limite.min(5000))),
            Peticion::ProbarRuta { ruta, usuario, mut clave, tarea, destino } => {
                if clave == SIN_CAMBIOS {
                    clave = self.datos.lock().unwrap().config.tarea(&tarea).and_then(|t| t.destinos.iter().find(|d| d.id() == destino))
                        .and_then(|d| if let Destino::Ruta { clave, .. } = d { Some(clave.clone()) } else { None }).unwrap_or_default();
                }
                Respuesta::Ruta(probar_ruta(&ruta, &usuario, &clave)?)
            }
            Peticion::IniciarVinculo { servicio, app, secreto } => {
                if app.trim().is_empty() {
                    return error("Falta el identificador de la app.");
                }
                let (app, secreto) = (app.trim().to_string(), secreto.trim().to_string());
                let (v, r) = match servicio {
                    Servicio::Dropbox => {
                        let (url, verificador) = Dropbox::iniciar_vinculo(&app);
                        // Con PKCE el secreto no se usa: ni se pide ni se guarda.
                        (Vinculo::Dropbox { app, secreto: String::new(), verificador }, Respuesta::Vinculo { url, codigo: String::new(), intervalo: 0 })
                    }
                    Servicio::GoogleDrive => {
                        let g = Drive::iniciar_vinculo(&app)?;
                        (Vinculo::Google { app, secreto, dispositivo: g.dispositivo }, Respuesta::Vinculo { url: g.direccion, codigo: g.codigo, intervalo: g.intervalo })
                    }
                };
                *self.vinculo.lock().unwrap() = Some(v);
                r
            }
            Peticion::CompletarVinculo { codigo } => self.completar_vinculo(&codigo)?,
            Peticion::BorrarCuenta(id) => {
                let mut d = self.datos.lock().unwrap();
                let usan: Vec<String> = d.config.tareas.iter()
                    .filter(|t| t.destinos.iter().any(|x| matches!(x, Destino::Nube { cuenta, .. } if *cuenta == id))).map(|t| t.nombre.clone()).collect();
                if !usan.is_empty() {
                    return error(format!("La usa {}. Quite primero ese destino.", texto::lista(&usan)));
                }
                let antes = d.config.clone();
                d.config.cuentas.retain(|c| c.id != id);
                self.guardar_o_volver(&mut d, antes)?;
                Respuesta::Hecho
            }
            Peticion::EspacioCuenta(id) => {
                let Some(c) = self.datos.lock().unwrap().config.cuenta(&id).cloned() else { return error("La cuenta ya no está vinculada") };
                let x = sin_reintentos(|p| nube::conectar(&c)?.cuenta(p))?;
                Respuesta::Cuenta { titular: x.titular, usado: x.usado, total: x.total }
            }
            Peticion::ChatsTelegram { token } => Respuesta::Chats(telegram::chats(&self.token(token)?)?),
            Peticion::ProbarTelegram { token, chat } => {
                let token = self.token(token)?;
                sin_reintentos(|p| telegram::enviar(&token, &chat, "👋 CaronteSync puede enviarle avisos.", p))?;
                Respuesta::Hecho
            }
            Peticion::Importar1x(carpeta) => Respuesta::Texto(self.importar(Path::new(carpeta.trim()))?),
            Peticion::Exportar => {
                // Sin claves ni permisos: el archivo se puede guardar en cualquier parte.
                let mut c = self.datos.lock().unwrap().config.clone();
                c.secretos(|s| s.clear());
                Respuesta::Config(Box::new(c))
            }
            Peticion::Cargar(nueva) => {
                self.cargar(nueva)?;
                Respuesta::Hecho
            }
        })
    }

    fn token(&self, t: String) -> R<String> {
        let t = if t == SIN_CAMBIOS { self.datos.lock().unwrap().config.telegram.token.clone() } else { t };
        if t.trim().is_empty() { error("Pegue primero el token del bot.") } else { Ok(t) }
    }

    fn guardar_o_volver(&self, d: &mut Datos, antes: Config) -> R<()> {
        self.guardar_config(d).inspect_err(|_| d.config = antes).con(|| "No se pudo guardar la configuración".into())
    }

    fn guardar_tarea(&self, mut t: Tarea) -> R<()> {
        t.nombre = t.nombre.trim().into();
        t.origen = t.origen.trim().into();
        t.validar().map_err(Fallo::Definitivo)?;
        if t.formato != Formato::Zip {
            externo::programa(t.formato)?;
        }
        for d in &mut t.destinos {
            if let Destino::Ruta { id, ruta, volumen, .. } = d {
                *ruta = ruta.trim().into();
                // Se anota qué disco es. Si no está conectado, se conserva lo que ya se sabía.
                match plataforma::volumen(ruta) {
                    Some(v) if v.externo => *volumen = Some(v),
                    Some(_) => *volumen = None,
                    None => {}
                }
                if id.is_empty() {
                    *id = nuevo_id();
                }
            } else if let Destino::Nube { id, .. } = d {
                if id.is_empty() {
                    *id = nuevo_id();
                }
            }
        }
        let mut g = self.datos.lock().unwrap();
        let d = &mut *g;
        if d.config.tareas.iter().any(|x| x.id != t.id && x.nombre.to_lowercase() == t.nombre.to_lowercase()) {
            return error("Ya hay una tarea con ese nombre.");
        }
        let vieja = d.config.tarea(&t.id).cloned();
        config::reponer_tarea(&mut t, vieja.as_ref());
        t.version_clave = vieja.as_ref().map_or(0, |v| v.version_clave + (v.clave != t.clave) as u32);
        if t.id.is_empty() {
            t.id = nuevo_id();
        }
        let antes = d.config.clone();
        let cambio_horario = vieja.as_ref().is_none_or(|v| v.horario != t.horario || v.activa != t.activa);
        let id = t.id.clone();
        let ids: Vec<String> = t.destinos.iter().map(|x| x.id().to_string()).collect();
        match d.config.tareas.iter_mut().find(|x| x.id == t.id) {
            Some(x) => *x = t,
            None => d.config.tareas.push(t),
        }
        self.guardar_o_volver(d, antes)?;
        let e: &mut EstadoTarea = d.estado.tareas.entry(id).or_default();
        if cambio_horario {
            e.referencia = Some(ahora());
        }
        e.faltan.retain(|f| ids.contains(f));
        e.reintento = None;
        self.guardar_estado(d);
        Ok(())
    }

    fn completar_vinculo(&self, codigo: &str) -> R<Respuesta> {
        let (servicio, app_id, app_secreto, permiso) = {
            let g = self.vinculo.lock().unwrap();
            match &*g {
                None => return error("Empiece de nuevo la vinculación."),
                Some(Vinculo::Dropbox { app, secreto, verificador }) => {
                    (Servicio::Dropbox, app.clone(), secreto.clone(), Dropbox::completar_vinculo(app, codigo, verificador)?)
                }
                Some(Vinculo::Google { app, secreto, dispositivo }) => match Drive::completar_vinculo(app, secreto, dispositivo)? {
                    None => return Ok(Respuesta::Pendiente),
                    Some(permiso) => (Servicio::GoogleDrive, app.clone(), secreto.clone(), permiso),
                },
            }
        };
        *self.vinculo.lock().unwrap() = None;
        let mut c = Cuenta { id: nuevo_id(), servicio, titular: String::new(), app_id, app_secreto, permiso };
        let x = sin_reintentos(|p| nube::conectar(&c)?.cuenta(p))?;
        c.titular = x.titular.clone();
        self.agregar_cuenta(c)?;
        Ok(Respuesta::Cuenta { titular: x.titular, usado: x.usado, total: x.total })
    }

    /// Volver a vincular la misma cuenta la actualiza, para que las tareas la sigan usando.
    fn agregar_cuenta(&self, mut c: Cuenta) -> R<String> {
        let mut d = self.datos.lock().unwrap();
        let antes = d.config.clone();
        let id = match d.config.cuentas.iter_mut().find(|x| x.servicio == c.servicio && x.titular == c.titular) {
            Some(x) => {
                c.id = x.id.clone();
                *x = c;
                x.id.clone()
            }
            None => {
                let id = c.id.clone();
                d.config.cuentas.push(c);
                id
            }
        };
        self.guardar_o_volver(&mut d, antes)?;
        Ok(id)
    }

    fn importar(&self, carpeta: &Path) -> R<String> {
        let t = importar::leer(carpeta)?;
        let mut hecho = vec![];
        let mut id_cuenta = None;
        if let Some(mut c) = t.cuenta {
            c.titular = sin_reintentos(|p| nube::conectar(&c)?.cuenta(p)).map(|x| x.titular).unwrap_or_default();
            hecho.push(format!("la cuenta de {}", c.servicio.nombre()));
            id_cuenta = Some(self.agregar_cuenta(c)?);
        }
        let mut d = self.datos.lock().unwrap();
        let antes = d.config.clone();
        if let Some(mut tarea) = t.tarea {
            for x in &mut tarea.destinos {
                if let (Destino::Nube { cuenta, .. }, Some(id)) = (x, &id_cuenta) {
                    *cuenta = id.clone();
                }
            }
            let mut n = 2;
            let nombre = tarea.nombre.clone();
            while d.config.tareas.iter().any(|x| x.nombre == tarea.nombre) {
                tarea.nombre = format!("{nombre} ({n})");
                n += 1;
            }
            hecho.push(format!("la tarea «{}», desactivada para que la revise", tarea.nombre));
            d.config.tareas.push(tarea);
        }
        if let Some(tg) = t.telegram.filter(|_| !d.config.telegram.listo()) {
            hecho.push("los avisos por Telegram".into());
            d.config.telegram = tg;
        }
        self.guardar_o_volver(&mut d, antes)?;
        Ok(format!("Se trajo {}.", texto::lista(&hecho)))
    }

    /// Reemplaza la configuración. Lo que ya estaba vinculado aquí conserva sus claves.
    fn cargar(&self, mut nueva: Config) -> R<()> {
        for t in &nueva.tareas {
            if t.id.is_empty() {
                return error("El archivo no es una configuración de CaronteSync.");
            }
        }
        let mut d = self.datos.lock().unwrap();
        for t in &mut nueva.tareas {
            let vieja = d.config.tarea(&t.id).cloned();
            t.secretos(|s| if s.is_empty() { *s = SIN_CAMBIOS.into() });
            config::reponer_tarea(t, vieja.as_ref());
            t.version_clave = vieja.map_or(t.version_clave, |v| v.version_clave + (v.clave != t.clave) as u32);
        }
        for c in &mut nueva.cuentas {
            if let Some(v) = d.config.cuenta(&c.id) {
                c.permiso = v.permiso.clone();
                c.app_secreto = v.app_secreto.clone();
            }
        }
        if nueva.telegram.token.is_empty() {
            nueva.telegram.token = d.config.telegram.token.clone();
        }
        let antes = std::mem::replace(&mut d.config, nueva);
        self.guardar_o_volver(&mut d, antes)
    }

    fn estado_general(&self) -> EstadoGeneral {
        let en_curso = self.en_curso.lock().unwrap().as_ref().map(|p| p.ver());
        let en_cola: Vec<String> = self.cola.lock().unwrap().iter().map(|p| p.tarea.clone()).collect();
        let d = self.datos.lock().unwrap();
        let ahora = ahora();
        let vacio = EstadoTarea::default();
        EstadoGeneral {
            version: crate::VERSION.into(),
            ahora: Some(ahora),
            en_curso,
            en_cola,
            pausa: d.estado.pausa,
            hay_rar: externo::hay_rar(),
            terminadas: self.terminadas.load(Ordering::Relaxed),
            revision: self.revision.load(Ordering::Relaxed),
            tareas: d.config.tareas.iter().map(|t| {
                let e = d.estado.tareas.get(&t.id).unwrap_or(&vacio);
                EstadoVisible {
                    id: t.id.clone(), nombre: t.nombre.clone(), origen: t.origen.clone(), destinos: destinos_texto(t, &d.config), activa: t.activa,
                    al_conectar: t.horario == Horario::Disco,
                    proxima: siguiente(&t.horario, e.referencia.unwrap_or(ahora).min(ahora)).map(|f| f.max(ahora)).filter(|_| t.activa),
                    ultima: e.ultima.as_ref().map(|u| u.fecha), ultima_correcta: e.ultima_correcta,
                    resultado: e.ultima.as_ref().map(|u| u.resultado), mensaje: e.ultima.as_ref().map_or(String::new(), |u| u.mensaje.clone()),
                }
            }).collect(),
        }
    }
}

fn destinos_texto(t: &Tarea, c: &Config) -> String {
    let mut vistos = HashMap::new();
    t.destinos.iter().map(|d| motor::nombre_destino(d, c)).filter(|n| vistos.insert(n.clone(), ()).is_none()).collect::<Vec<_>>().join(", ")
}

/// Con alguien esperando en la ventana no se reintenta durante minutos.
fn sin_reintentos<T>(f: impl FnOnce(&Progreso) -> R<T>) -> R<T> {
    let detener = Arc::new(AtomicBool::new(false));
    let p = Progreso::nuevo(EnCurso::default(), detener.clone());
    let fin = Arc::new(AtomicBool::new(false));
    let fin2 = fin.clone();
    std::thread::spawn(move || {
        for _ in 0..100 {
            std::thread::sleep(std::time::Duration::from_millis(200));
            if fin2.load(Ordering::Relaxed) {
                return;
            }
        }
        detener.store(true, Ordering::Relaxed);
    });
    let r = f(&p);
    fin.store(true, Ordering::Relaxed);
    match r {
        Err(Fallo::Detenido) => error("No hubo respuesta. Revise la conexión a internet."),
        otro => otro,
    }
}

fn probar_ruta(ruta: &str, usuario: &str, clave: &str) -> R<InfoRuta> {
    let ruta = ruta.trim();
    let _c = plataforma::conectar_red(ruta, usuario, clave)?;
    let p = Path::new(ruta);
    let espacio = plataforma::espacio(p);
    let existe = p.is_dir();
    if existe {
        // Escribir de verdad es la única prueba fiable de los permisos.
        let prueba = p.join(format!(".caronte-{}.tmp", nuevo_id()));
        std::fs::write(&prueba, b"prueba").con(|| "No se puede escribir en esa carpeta".into())?;
        let _ = std::fs::remove_file(&prueba);
    } else if ruta.starts_with(r"\\") {
        std::fs::read_dir(p).con(|| "No se puede abrir la carpeta de red".into())?;
    }
    Ok(InfoRuta { existe, libre: espacio.map(|e| e.libre), total: espacio.map(|e| e.total), volumen: plataforma::volumen(ruta) })
}
