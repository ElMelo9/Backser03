//! Pantalla de inicio y resumen junto al reloj.

use crate::*;
use nucleo::historial::Resultado;
use nucleo::protocolo::EstadoVisible;
use nucleo::texto;
use slint::{ModelRc, VecModel};

pub fn conectar(c: &Ctx, v: &Principal, p: &Panel) {
    let a = v.global::<App>();
    let pp = p.global::<App>();
    let x = c.clone();
    a.on_accion_tarea(move |id| {
        let copiando = x.m.lock().unwrap().estado.as_ref().and_then(|e| e.en_curso.as_ref()).is_some_and(|e| e.tarea == id.as_str());
        if copiando {
            detener(&x);
        } else {
            x.pedir(Peticion::Ejecutar(id.into()), |_, v, _| avisar(v, "La copia empieza enseguida.", false));
        }
    });
    let x = c.clone();
    a.on_detener(move || detener(&x));
    let x = c.clone();
    pp.on_detener(move || detener(&x));
    let x = c.clone();
    a.on_pausar(move |m| pausar(&x, m));
    let x = c.clone();
    pp.on_pausar(move |m| pausar(&x, m));
    let x = c.clone();
    pp.on_abrir_ventana(move || {
        if let (Some(v), Some(p)) = (x.v.upgrade(), x.p.upgrade()) {
            let _ = p.hide();
            sistema::mostrar(&v);
        }
    });
    let w = c.v.clone();
    a.on_arreglar_servicio(move || {
        if let Some(v) = w.upgrade() {
            match sistema::iniciar_servicio() {
                Ok(()) => avisar(&v, "Iniciando el servicio... puede tardar unos segundos.", false),
                Err(e) => avisar(&v, &e, true),
            }
        }
    });
}

fn detener(c: &Ctx) {
    c.pedir(Peticion::Detener, |_, v, _| avisar(v, "Deteniendo la copia...", false));
}

fn pausar(c: &Ctx, minutos: i32) {
    c.pedir(Peticion::Pausar { minutos: minutos.max(0) as u32 }, |_, _, _| {});
}

/// Color: 0 bien, 1 espera, 2 error, 3 en curso, 4 neutro
pub fn color(r: Option<Resultado>) -> i32 {
    match r {
        Some(Resultado::Correcta) => 0,
        Some(Resultado::ConAvisos | Resultado::EsperaDisco | Resultado::Detenida) => 1,
        Some(Resultado::Error) => 2,
        None => 4,
    }
}

fn fila(t: &EstadoVisible, e: &EstadoGeneral) -> FilaTarea {
    let ahora = e.ahora.unwrap_or_default();
    let f = |x: Option<chrono::NaiveDateTime>| x.map(|f| texto::fecha(f, ahora)).unwrap_or_default();
    let curso = e.en_curso.as_ref().filter(|c| c.tarea == t.id);
    let en_cola = e.en_cola.contains(&t.id);
    let (mut estado, mut detalle) = match t.resultado {
        None => ("Sin copias todavía".to_string(), String::new()),
        Some(Resultado::Correcta) => ("Correcta".into(), f(t.ultima)),
        Some(Resultado::ConAvisos) => ("Con avisos".into(), t.mensaje.clone()),
        Some(Resultado::EsperaDisco) => ("Esperando un disco".into(), t.mensaje.clone()),
        Some(Resultado::Detenida) => ("Detenida".into(), f(t.ultima)),
        Some(Resultado::Error) => ("Error".into(), t.mensaje.clone()),
    };
    let mut color = color(t.resultado);
    if let Some(c) = curso {
        estado = format!("Copiando, {:.0} %", c.porcentaje);
        detalle = t.ultima_correcta.map(|x| format!("Última: {}", texto::fecha(x, ahora))).unwrap_or_default();
        color = 3;
    } else if en_cola {
        estado = "En cola".into();
        color = 3;
    }
    FilaTarea {
        id: t.id.as_str().into(), nombre: t.nombre.as_str().into(), origen: t.origen.as_str().into(), destinos: t.destinos.as_str().into(),
        estado: estado.into(), detalle: detalle.into(), color,
        proxima: if !t.activa { "Desactivada".into() } else if t.al_conectar { "Al conectar el disco".into() } else { f(t.proxima).into() },
        accion: if curso.is_some() { "Detener" } else if en_cola { "En cola" } else if t.resultado == Some(Resultado::Error) { "Reintentar" } else { "Copiar ahora" }.into(),
        activa: t.activa,
    }
}

pub fn mostrar(c: &Ctx, v: &Principal, problema: &str) {
    let m = c.m.lock().unwrap();
    let a = v.global::<App>();
    let panel = c.p.upgrade();
    let pp = panel.as_ref().map(|p| p.global::<App>());
    let e = m.estado.as_ref();
    a.set_servicio_activo(e.is_some());
    a.set_servicio_problema(problema.into());
    if let Some(p) = &pp {
        p.set_servicio_activo(e.is_some());
    }
    let vacio = EstadoGeneral::default();
    let e = e.unwrap_or(&vacio);
    let ahora = e.ahora.unwrap_or_default();

    let cruce = e.en_curso.as_ref().map(|x| {
        let faltan = if x.velocidad > 0 && x.total > x.hecho { texto::duracion((x.total - x.hecho) / x.velocidad) } else { String::new() };
        Cruce {
            activo: true, id: x.tarea.as_str().into(), nombre: x.nombre.as_str().into(), fase: x.fase.as_str().into(),
            origen: x.origen.as_str().into(), destinos: x.destinos.as_str().into(), parte: x.porcentaje / 100.0,
            porcentaje: format!("{:.0} %", x.porcentaje).into(),
            hecho: if x.total > 0 { format!("{} de {}", texto::tamano(x.hecho), texto::tamano(x.total)).into() } else { "".into() },
            velocidad: if x.velocidad > 0 { format!("{}/s", texto::tamano(x.velocidad)).into() } else { "".into() },
            // Es lo que falta de esta fase, no de toda la copia.
            faltan: if faltan.is_empty() { "".into() } else { format!("{}: faltan {faltan}", x.fase).into() },
        }
    }).unwrap_or_default();
    let pausa: slint::SharedString = e.pausa.map(|f| format!("Copias en pausa hasta {}", texto::fecha(f, ahora))).unwrap_or_default().into();
    if a.get_cruce() != cruce {
        a.set_cruce(cruce.clone());
    }
    a.set_pausa(pausa.clone());

    // Las que tienen problemas, primero.
    let mut filas: Vec<FilaTarea> = e.tareas.iter().map(|t| fila(t, e)).collect();
    let orden = |f: &FilaTarea| match (f.activa, f.color) { (false, _) => 9, (_, 2) => 0, (_, 1) => 1, _ => 2 };
    filas.sort_by_key(orden);
    let n = |f: &dyn Fn(&FilaTarea) -> bool| filas.iter().filter(|x| x.activa && f(x)).count();
    let (bien, espera, error) = (n(&|x| x.color == 0 || x.color == 3), n(&|x| x.color == 1), n(&|x| x.color == 2));
    let mut partes = vec![];
    if bien > 0 { partes.push(format!("{bien} al día")); }
    if espera > 0 { partes.push(format!("{espera} por revisar")); }
    if error > 0 { partes.push(format!("{error} con error")); }
    a.set_resumen_inicio(texto::lista(&partes).into());
    let modelo = a.get_tareas();
    if !iguales(&modelo, &filas) {
        a.set_tareas(ModelRc::new(VecModel::from(filas.clone())));
    }

    if let Some(p) = &pp {
        if p.get_cruce() != cruce {
            p.set_cruce(cruce.clone());
        }
        p.set_pausa(pausa);
        let lista: Vec<FilaPanel> = filas.iter().filter(|f| f.activa && f.id != cruce.id).take(6).map(|f| match f.color {
            2 => FilaPanel { nombre: f.nombre.clone(), texto: if f.detalle.is_empty() { f.estado.clone() } else { f.detalle.clone() }, color: 2 },
            1 => FilaPanel { nombre: f.nombre.clone(), texto: f.estado.clone(), color: 1 },
            _ => FilaPanel { nombre: f.nombre.clone(), texto: f.proxima.clone(), color: 4 },
        }).collect();
        if !iguales(&p.get_panel(), &lista) {
            p.set_panel(ModelRc::new(VecModel::from(lista)));
        }
    }
    #[cfg(windows)]
    bandeja::actualizar(m.estado.as_ref(), &filas);
}

/// Cambiar el modelo solo si cambió algo: si no, la ventana se redibuja cada segundo.
pub fn iguales<T: PartialEq + Clone + 'static>(m: &ModelRc<T>, v: &[T]) -> bool {
    use slint::Model;
    m.row_count() == v.len() && m.iter().zip(v).all(|(a, b)| a == *b)
}
