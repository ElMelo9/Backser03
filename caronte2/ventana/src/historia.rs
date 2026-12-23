//! Pantalla de historial.

use crate::*;
use nucleo::historial::{Ejecucion, Resultado};
use nucleo::texto;
use chrono::NaiveDateTime;
use slint::{ModelRc, SharedString, VecModel};

pub fn conectar(c: &Ctx, v: &Principal) {
    let a = v.global::<App>();
    let x = c.clone();
    a.on_filtrar(move || {
        if let Some(v) = x.v.upgrade() {
            v.global::<App>().set_elegida(-1);
            mostrar(&x, &v);
        }
    });
    let x = c.clone();
    a.on_elegir(move |i| {
        if let Some(v) = x.v.upgrade() {
            detalle(&x, &v, i);
        }
    });
    let x = c.clone();
    a.on_abrir_lugar(move || {
        let Some(v) = x.v.upgrade() else { return };
        let i = v.global::<App>().get_elegida();
        let lugar = elegida(&x, i).map(|e| e.lugar).unwrap_or_default();
        if let Err(e) = sistema::abrir_lugar(&lugar) {
            avisar(&v, &e, true);
        }
    });
    let x = c.clone();
    a.on_exportar(move || {
        let filas = { let m = x.m.lock().unwrap(); m.visibles.iter().map(|&i| m.historial[i].clone()).collect::<Vec<_>>() };
        x.aparte(move || {
            let r = rfd::FileDialog::new().set_title("Exportar el historial").set_file_name("historial-caronte.csv").add_filter("Excel (CSV)", &["csv"]).save_file()?;
            Some(std::fs::write(&r, csv(&filas)).map(|_| r))
        }, |_, v, r| match r {
            Some(Ok(p)) => avisar(v, &format!("Guardado en {}", p.display()), false),
            Some(Err(e)) => avisar(v, &format!("No se pudo guardar: {e}"), true),
            None => {}
        });
    });
}

fn fecha(s: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S").ok()
}

fn cuando(s: &str) -> String {
    fecha(s).map(|f| texto::fecha(f, chrono::Local::now().naive_local())).unwrap_or_else(|| s.into())
}

fn nombre(r: Resultado) -> &'static str {
    match r {
        Resultado::Correcta => "Correcta",
        Resultado::ConAvisos => "Con avisos",
        Resultado::EsperaDisco => "Falta un disco",
        Resultado::Error => "Error",
        Resultado::Detenida => "Detenida",
    }
}

pub fn mostrar(c: &Ctx, v: &Principal) {
    let a = v.global::<App>();
    let mut m = c.m.lock().unwrap();
    // Tareas borradas incluidas: su historial sigue ahí.
    let mut nombres: Vec<String> = m.historial.iter().map(|e| e.nombre.clone()).collect();
    nombres.sort_by_key(|n| n.to_lowercase());
    nombres.dedup();
    let elegido = nombres.get((a.get_filtro_tarea() - 1).max(-1) as usize).cloned().filter(|_| a.get_filtro_tarea() > 0);
    let lista: Vec<SharedString> = std::iter::once("Todas las tareas".into()).chain(nombres.iter().map(|n| n.as_str().into())).collect();
    if !inicio::iguales(&a.get_filtro_tareas(), &lista) {
        a.set_filtro_tareas(ModelRc::new(VecModel::from(lista)));
    }
    let r = a.get_filtro_resultado();
    m.visibles = (0..m.historial.len()).filter(|&i| {
        let e = &m.historial[i];
        elegido.as_ref().is_none_or(|n| *n == e.nombre) && match r {
            1 => e.resultado.copio(),
            2 => matches!(e.resultado, Resultado::Error | Resultado::ConAvisos),
            _ => true,
        }
    }).collect();
    let filas: Vec<FilaHistorial> = m.visibles.iter().map(|&i| {
        let e = &m.historial[i];
        FilaHistorial {
            tarea: e.nombre.as_str().into(), inicio: cuando(&e.inicio).into(), resultado: nombre(e.resultado).into(), color: inicio::color(Some(e.resultado)),
            tamano: if e.tamano > 0 { texto::tamano(e.tamano).into() } else { "—".into() }, duracion: texto::duracion(e.segundos).into(),
        }
    }).collect();
    let n = filas.len() as i32;
    if !inicio::iguales(&a.get_historial(), &filas) {
        a.set_historial(ModelRc::new(VecModel::from(filas)));
    }
    drop(m);
    if n > 0 {
        detalle(c, v, a.get_elegida().clamp(0, n - 1));
    } else {
        a.set_elegida(-1);
    }
}

fn elegida(c: &Ctx, i: i32) -> Option<Ejecucion> {
    let m = c.m.lock().unwrap();
    m.visibles.get(usize::try_from(i).ok()?).map(|&k| m.historial[k].clone())
}

fn detalle(c: &Ctx, v: &Principal, i: i32) {
    let a = v.global::<App>();
    let Some(e) = elegida(c, i) else { return };
    a.set_elegida(i);
    a.set_h_titulo(e.nombre.as_str().into());
    a.set_h_fecha(format!("{}, durante {}", cuando(&e.inicio), texto::duracion(e.segundos)).into());
    let mut r = vec![];
    if !e.mensaje.is_empty() && e.resultado != Resultado::ConAvisos {
        r.push(format!("{}.", e.mensaje.trim_end_matches('.')));
    }
    if e.tamano > 0 && e.originales > e.tamano {
        r.push(format!("{} quedaron en {}: un {} % menos.", texto::tamano(e.originales), texto::tamano(e.tamano), (100 - e.tamano * 100 / e.originales).min(99)));
    }
    if r.is_empty() {
        r.push(format!("{}.", nombre(e.resultado)));
    }
    a.set_h_resumen(r.join(" ").into());
    a.set_h_pasos(ModelRc::new(VecModel::from(e.pasos.iter().map(|p| FilaPaso {
        nombre: p.nombre.as_str().into(), detalle: p.detalle.as_str().into(), tiempo: texto::duracion(p.segundos).into(), bien: p.bien,
    }).collect::<Vec<_>>())));
    a.set_h_avisos(ModelRc::new(VecModel::from(e.avisos.iter().take(50).map(|x| SharedString::from(x.as_str())).collect::<Vec<_>>())));
    a.set_h_lugar(!e.lugar.is_empty());
}

/// Separado por punto y coma y con marca UTF-8: es lo que abre bien Excel en español.
fn csv(filas: &[Ejecucion]) -> String {
    let c = |s: &str| {
        // Un texto que empieza con = + - @ Excel lo tomaría como fórmula.
        let s = if s.starts_with(['=', '+', '-', '@']) { format!("'{s}") } else { s.to_string() };
        format!("\"{}\"", s.replace('"', "\"\""))
    };
    let mut t = String::from("\u{feff}Tarea;Inicio;Resultado;Mensaje;Archivo;Tamaño original (bytes);Tamaño de la copia (bytes);Duración (s);Nuevos;Reutilizados\r\n");
    for e in filas {
        t += &format!("{};{};{};{};{};{};{};{};{};{}\r\n", c(&e.nombre), e.inicio.replace('T', " "), nombre(e.resultado), c(&e.mensaje), c(&e.archivo),
                      e.originales, e.tamano, e.segundos, e.nuevos, e.reutilizados);
    }
    t
}
