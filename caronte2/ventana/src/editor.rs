//! Crear y editar una tarea.

use crate::*;
use nucleo::modelo::*;
use nucleo::protocolo::InfoRuta;
use nucleo::{plataforma, texto};
use slint::{Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

/// La tarea tal como vino del servicio: conserva lo que la ventana no muestra.
type Original = Rc<RefCell<Tarea>>;

pub fn conectar(c: &Ctx, v: &Principal) {
    let a = v.global::<App>();
    let original: Original = Rc::default();
    a.set_ed_destinos(ModelRc::new(VecModel::default()));

    let (x, o) = (c.clone(), original.clone());
    a.on_nueva_tarea(move || {
        let Some(v) = x.v.upgrade() else { return };
        let t = Tarea {
            destinos: vec![Destino::Ruta { id: String::new(), ruta: String::new(), volumen: None, usuario: String::new(), clave: String::new() }],
            ..Default::default()
        };
        abrir(&x, &v, &o, t);
    });
    let (x, o) = (c.clone(), original.clone());
    a.on_editar_tarea(move |id| {
        let Some(v) = x.v.upgrade() else { return };
        let t = x.m.lock().unwrap().config.tarea(&id).cloned();
        match t {
            Some(t) => abrir(&x, &v, &o, t),
            None => x.recargar(),
        }
    });
    let (x, o) = (c.clone(), original.clone());
    a.on_cambio(move || if let Some(v) = x.v.upgrade() { refrescar(&x, &v, &o) });
    let x = c.clone();
    a.on_alternar_dia(move |i| {
        let Some(v) = x.v.upgrade() else { return };
        let a = v.global::<App>();
        let mut d: Vec<bool> = a.get_ed_dias().iter().collect();
        if let Some(b) = d.get_mut(i as usize) {
            *b = !*b;
        }
        a.set_ed_dias(ModelRc::new(VecModel::from(d)));
        a.invoke_cambio();
    });
    let x = c.clone();
    a.on_agregar_destino(move |nube| {
        let Some(v) = x.v.upgrade() else { return };
        let a = v.global::<App>();
        if nube && x.m.lock().unwrap().config.cuentas.is_empty() {
            // Se vincula aquí mismo, sin perder lo que se lleva escrito.
            avisar(&v, "Vincule una cuenta y pulse otra vez «Agregar nube».", false);
            a.invoke_abrir_vinculo();
            return;
        }
        let nombre = Some(a.get_ed_nombre().trim().to_string()).filter(|n| !n.is_empty()).unwrap_or("CaronteSync".into());
        let d = FilaDestino { nube, carpeta: if nube { format!("/Respaldos/{nombre}").into() } else { "".into() }, ..Default::default() };
        poner_destinos(&a, |l| l.push(d));
        let i = a.get_ed_destinos().row_count() - 1;
        a.invoke_destino_cambio(i as i32);
        probar(&x, &v, i);
    });
    let x = c.clone();
    a.on_quitar_destino(move |i| {
        let Some(v) = x.v.upgrade() else { return };
        let a = v.global::<App>();
        poner_destinos(&a, |l| { if (i as usize) < l.len() { l.remove(i as usize); } });
        a.invoke_cambio();
    });
    let x = c.clone();
    a.on_destino_cambio(move |i| {
        let Some(v) = x.v.upgrade() else { return };
        let a = v.global::<App>();
        let m = a.get_ed_destinos();
        if let Some(mut d) = m.row_data(i as usize) {
            anotar_sin_probar(&x, &a, &mut d);
            m.set_row_data(i as usize, d);
        }
        a.invoke_cambio();
    });
    let x = c.clone();
    a.on_probar_destino(move |i| if let Some(v) = x.v.upgrade() { probar(&x, &v, i as usize) });

    let x = c.clone();
    a.on_examinar_origen(move || {
        let Some(v) = x.v.upgrade() else { return };
        elegir_carpeta(&x, "¿Qué carpeta quiere copiar?", v.global::<App>().get_ed_origen().into(), |_, v, r| {
            let a = v.global::<App>();
            a.set_ed_origen(r.as_str().into());
            if a.get_ed_nombre().is_empty() {
                a.set_ed_nombre(r.rsplit(['\\', '/']).next().unwrap_or("").into());
            }
            a.invoke_cambio();
        });
    });
    let x = c.clone();
    a.on_examinar_destino(move |i| {
        let Some(v) = x.v.upgrade() else { return };
        let actual = v.global::<App>().get_ed_destinos().row_data(i as usize).map(|d| d.ruta.to_string()).unwrap_or_default();
        elegir_carpeta(&x, "¿Dónde guardar las copias?", actual, move |c, v, r| {
            let a = v.global::<App>();
            let m = a.get_ed_destinos();
            if let Some(mut d) = m.row_data(i as usize) {
                d.red = es_red(&r);
                d.ruta = r.as_str().into();
                m.set_row_data(i as usize, d);
            }
            a.invoke_cambio();
            probar(c, v, i as usize);
        });
    });
    let (x, o) = (c.clone(), original.clone());
    a.on_guardar_tarea(move || {
        let Some(v) = x.v.upgrade() else { return };
        let a = v.global::<App>();
        a.set_ed_error("".into());
        let t = match armar(&x, &a, &o.borrow()) {
            Ok(t) => t,
            Err(e) => return a.set_ed_error(e.into()),
        };
        a.set_ocupado(true);
        x.aparte(move || pedir(&Peticion::GuardarTarea(t)), |c, v, r| {
            let a = v.global::<App>();
            a.set_ocupado(false);
            match r {
                Ok(_) => {
                    a.set_pagina("inicio".into());
                    avisar(v, "Tarea guardada.", false);
                    c.recargar();
                }
                Err(e) => a.set_ed_error(e.to_string().into()),
            }
        });
    });
    let x = c.clone();
    a.on_borrar_tarea(move || {
        let Some(v) = x.v.upgrade() else { return };
        x.pedir(Peticion::BorrarTarea(v.global::<App>().get_ed_id().into()), |c, v, _| {
            v.global::<App>().set_pagina("inicio".into());
            avisar(v, "Tarea borrada. Sus copias se conservan.", false);
            c.recargar();
        });
    });
}

/// Los diálogos bloquean: van en otro hilo. Una unidad de red se cambia por su ruta completa,
/// porque el servicio no ve las letras de la sesión del usuario.
pub fn elegir_carpeta(c: &Ctx, titulo: &'static str, actual: String, luego: impl FnOnce(&Ctx, &Principal, String) + Send + 'static) {
    c.aparte(move || {
        let mut d = rfd::FileDialog::new().set_title(titulo);
        let p = PathBuf::from(&actual);
        if !actual.is_empty() && p.is_dir() {
            d = d.set_directory(p);
        }
        d.pick_folder().map(|p| plataforma::ruta_real(&p.to_string_lossy()))
    }, |c, v, r| if let Some(r) = r { luego(c, v, r) });
}

fn es_red(r: &str) -> bool {
    r.trim().starts_with(r"\\")
}

fn poner_destinos(a: &App, f: impl FnOnce(&mut Vec<FilaDestino>)) {
    let mut l: Vec<FilaDestino> = a.get_ed_destinos().iter().collect();
    f(&mut l);
    a.set_ed_destinos(ModelRc::new(VecModel::from(l)));
}

fn abrir(c: &Ctx, v: &Principal, o: &Original, t: Tarea) {
    let a = v.global::<App>();
    a.set_ed_id(t.id.as_str().into());
    a.set_ed_nombre(t.nombre.as_str().into());
    a.set_ed_activa(t.activa);
    a.set_ed_origen(t.origen.as_str().into());
    a.set_ed_excluir(t.excluir.join("; ").into());
    a.set_ed_cambios(t.modo == Modo::Cambios);
    a.set_ed_formato(match t.formato { Formato::Zip => 0, Formato::SieteZ => 1, Formato::Rar => 2 });
    a.set_ed_cifrar(!t.clave.is_empty());
    a.set_ed_clave_guardada(t.clave == SIN_CAMBIOS);
    a.set_ed_clave("".into());
    a.set_ed_clave2("".into());
    a.set_ed_mostrar(false);
    let mut dias = [true, true, true, true, true, false, false];
    match &t.horario {
        Horario::Dias { dias: d, hora } => {
            dias = *d;
            a.set_ed_horario(0);
            a.set_ed_hora(hora.as_str().into());
        }
        Horario::Horas { cada } => {
            a.set_ed_horario(1);
            a.set_ed_cada(cada.to_string().into());
        }
        Horario::Disco => a.set_ed_horario(2),
    }
    a.set_ed_dias(ModelRc::new(VecModel::from(dias.to_vec())));
    a.set_ed_todas(t.guardar.todas);
    a.set_ed_diarias(t.guardar.diarias.to_string().into());
    a.set_ed_semanales(t.guardar.semanales.to_string().into());
    a.set_ed_mensuales(t.guardar.mensuales.to_string().into());
    let nombres: Vec<SharedString> = c.m.lock().unwrap().config.cuentas.iter().map(|x| nombre_cuenta(x).into()).collect();
    a.set_cuentas_nombres(ModelRc::new(VecModel::from(nombres)));
    let filas: Vec<FilaDestino> = t.destinos.iter().map(|d| {
        let mut f = match d {
            Destino::Ruta { id, ruta, usuario, clave, .. } => FilaDestino {
                id: id.as_str().into(), ruta: ruta.as_str().into(), red: es_red(ruta), usuario: usuario.as_str().into(), clave: clave.as_str().into(), ..Default::default()
            },
            Destino::Nube { id, cuenta, carpeta } => FilaDestino {
                id: id.as_str().into(), nube: true, carpeta: carpeta.as_str().into(),
                cuenta: c.m.lock().unwrap().config.cuentas.iter().position(|x| x.id == *cuenta).map_or(-1, |i| i as i32), ..Default::default()
            },
        };
        anotar_sin_probar(c, &a, &mut f);
        f
    }).collect();
    let n = filas.len();
    a.set_ed_destinos(ModelRc::new(VecModel::from(filas)));
    a.set_ed_error("".into());
    a.set_confirmar_borrar(false);
    *o.borrow_mut() = t;
    refrescar(c, v, o);
    a.set_pagina("tarea".into());
    (0..n).for_each(|i| probar(c, v, i));
}

pub fn nombre_cuenta(c: &Cuenta) -> String {
    if c.titular.is_empty() { c.servicio.nombre().into() } else { format!("{} · {}", c.servicio.nombre(), c.titular) }
}

/// Lo que se puede decir de un destino sin preguntarle al servicio.
fn anotar_sin_probar(c: &Ctx, a: &App, d: &mut FilaDestino) {
    let unidad = |r: &str| r.trim().get(..2).filter(|u| u.ends_with(':')).map(str::to_uppercase);
    (d.nota, d.color) = if d.nube {
        match c.m.lock().unwrap().config.cuentas.get(d.cuenta.max(-1) as usize) {
            Some(_) => ("Sube directo por internet.".into(), 4),
            None => ("Elija una cuenta. Se vinculan en Ajustes.".into(), 2),
        }
    } else {
        d.red = es_red(&d.ruta);
        if d.ruta.trim().is_empty() {
            ("Elija una carpeta, un disco externo o una carpeta de red.".into(), 4)
        } else if d.red {
            ("Carpeta de red. Escriba una cuenta con permiso para guardar ahí, salvo que esté abierta a todos.".into(), 4)
        } else if unidad(&d.ruta).is_some() && unidad(&d.ruta) == unidad(&a.get_ed_origen()) {
            ("Está en el mismo disco que el origen: si ese disco falla, se pierden los dos.".into(), 1)
        } else {
            ("".into(), 4)
        }
    };
}

fn probar(c: &Ctx, v: &Principal, i: usize) {
    let a = v.global::<App>();
    let Some(d) = a.get_ed_destinos().row_data(i) else { return };
    let poner = move |v: &Principal, antes: &FilaDestino, nota: String, color: i32| {
        let a = v.global::<App>();
        let m = a.get_ed_destinos();
        // Si mientras tanto cambió la ruta, la respuesta ya no vale.
        if let Some(mut d) = m.row_data(i).filter(|d| d.ruta == antes.ruta && d.cuenta == antes.cuenta && d.nube == antes.nube) {
            d.nota = nota.into();
            d.color = color;
            m.set_row_data(i, d);
        }
    };
    if d.nube {
        let Some(id) = c.m.lock().unwrap().config.cuentas.get(d.cuenta.max(-1) as usize).map(|x| x.id.clone()) else { return };
        c.aparte(move || pedir(&Peticion::EspacioCuenta(id)), move |_, v, r| match r {
            Ok(Respuesta::Cuenta { usado, total, .. }) => {
                let nota = match total {
                    Some(t) => format!("Cuenta vinculada, libres {} de {}.", texto::tamano(t.saturating_sub(usado)), texto::tamano(t)),
                    None => "Cuenta vinculada, sin límite de espacio.".into(),
                };
                let poco = total.is_some_and(|t| t.saturating_sub(usado) < t / 50);
                poner(v, &d, nota, if poco { 1 } else { 0 });
            }
            Ok(_) => {}
            Err(e) => poner(v, &d, e.to_string(), 2),
        });
        return;
    }
    if d.ruta.trim().is_empty() {
        return;
    }
    let p = Peticion::ProbarRuta { ruta: d.ruta.trim().into(), usuario: d.usuario.trim().into(), clave: d.clave.to_string(), tarea: a.get_ed_id().into(), destino: d.id.to_string() };
    let mismo_disco = d.color == 1;
    c.aparte(move || pedir(&p), move |_, v, r| match r {
        Ok(Respuesta::Ruta(x)) => {
            let (nota, color) = describir(&x);
            let nota = if mismo_disco { format!("{nota} {}", d.nota) } else { nota };
            poner(v, &d, nota, if mismo_disco { 1 } else { color });
        }
        Ok(_) => {}
        Err(e) => poner(v, &d, e.to_string(), 2),
    });
}

fn describir(x: &InfoRuta) -> (String, i32) {
    let libre = x.libre.map(|l| format!("libres {}", texto::tamano(l))).unwrap_or_default();
    match &x.volumen {
        Some(v) if v.externo => {
            let nombre = if v.etiqueta.is_empty() { "Disco externo".into() } else { format!("{}, disco externo", v.etiqueta) };
            (format!("{nombre} conectado, {libre}. Se reconocerá aunque cambie de letra."), 0)
        }
        None if x.libre.is_none() => ("No se encuentra. Si es un disco externo, conéctelo antes de guardar para poder reconocerlo.".into(), 1),
        _ if x.existe => (format!("Carpeta disponible, {libre}."), 0),
        _ => (format!("La carpeta se creará, {libre}."), 0),
    }
}

fn numero(s: &str) -> u32 {
    s.trim().parse().unwrap_or(0)
}

/// Actualiza la frase de resumen y las notas.
fn refrescar(c: &Ctx, v: &Principal, o: &Original) {
    let a = v.global::<App>();
    a.set_ed_error("".into());
    let (nota, color) = nota_clave(&a);
    a.set_ed_nota_clave(nota.into());
    a.set_ed_color_clave(color);
    let hay_rar = c.m.lock().unwrap().estado.as_ref().is_none_or(|e| e.hay_rar);
    a.set_ed_nota_formato(match a.get_ed_formato() {
        0 if a.get_ed_cifrar() => "Con clave, se abre con 7-Zip o WinRAR.",
        0 => "Se abre en cualquier Windows.",
        1 => "Se abre con 7-Zip o WinRAR.",
        _ if hay_rar => "Usa el WinRAR de este equipo.",
        _ => "No se encontró WinRAR en este equipo. Instálelo o elija otro formato.",
    }.into());
    if let Ok(t) = armar_sin_validar(c, &a, &o.borrow()) {
        a.set_ed_resumen(frase(&t, &c.m.lock().unwrap().config).into());
    }
}

fn nota_clave(a: &App) -> (&'static str, i32) {
    let (c1, c2) = (a.get_ed_clave(), a.get_ed_clave2());
    if c1.is_empty() && c2.is_empty() {
        return if a.get_ed_clave_guardada() { ("Se usa la clave guardada. Para cambiarla, escriba otra: las copias anteriores conservan la suya.", 4) } else { ("Escriba una clave.", 2) };
    }
    let formato = [Formato::Zip, Formato::SieteZ, Formato::Rar][a.get_ed_formato().clamp(0, 2) as usize];
    if clave_valida(formato, &c1).is_err() {
        ("Use una clave sin acentos ni ñ: otros programas podrían no abrir la copia. En 7z sí se pueden usar.", 2)
    } else if c1 != c2 {
        ("Las claves no son iguales.", 2)
    } else if c1.chars().count() < 8 {
        ("Use al menos 8 caracteres; mejor 12 o más.", 2)
    } else {
        ("Anótela también fuera de este equipo: CaronteSync no puede recuperarla.", 4)
    }
}

fn frase(t: &Tarea, c: &Config) -> String {
    let origen = if t.origen.is_empty() { "la carpeta que elija" } else { &t.origen };
    let destinos: Vec<String> = t.destinos.iter().filter_map(|d| match d {
        Destino::Ruta { ruta, .. } => Some(ruta.trim().to_string()).filter(|r| !r.is_empty()),
        Destino::Nube { cuenta, .. } => c.cuenta(cuenta).map(|x| x.servicio.nombre().to_string()),
    }).collect();
    let cuando = match &t.horario {
        Horario::Dias { dias, hora } => {
            let d: Vec<String> = texto::DIAS.iter().zip(dias).filter(|x| *x.1).map(|x| x.0.to_string()).collect();
            match dias {
                [true, true, true, true, true, true, true] => format!("todos los días a las {hora}"),
                [true, true, true, true, true, false, false] => format!("de lunes a viernes a las {hora}"),
                _ if d.is_empty() => "sin ningún día elegido".into(),
                _ => format!("los {} a las {hora}", texto::lista(&d)),
            }
        }
        Horario::Horas { cada: 1 } => "cada hora".into(),
        Horario::Horas { cada } => format!("cada {cada} horas"),
        Horario::Disco => "cada vez que se conecte el disco".into(),
    };
    let g = &t.guardar;
    let guarda = if g.todas {
        "Guarda todas las copias, sin borrar ninguna.".to_string()
    } else {
        let l: Vec<String> = [(g.diarias, "diarias"), (g.semanales, "semanales"), (g.mensuales, "mensuales")].iter()
            .filter(|x| x.0 > 0).map(|x| format!("{} {}", x.0, x.1)).collect();
        if l.is_empty() { "Falta indicar cuántas copias guardar.".into() } else { format!("Guarda las últimas copias: {}.", texto::lista(&l)) }
    };
    format!("Copia {origen} en un {}{} a {}, {cuando}. {guarda}", t.formato.nombre(), if t.clave.is_empty() { "" } else { " con clave" },
            if destinos.is_empty() { "ningún destino todavía".into() } else { texto::lista(&destinos) })
}

fn armar(c: &Ctx, a: &App, o: &Tarea) -> Result<Tarea, String> {
    if a.get_ed_cifrar() {
        let (nota, color) = nota_clave(a);
        if color == 2 {
            return Err(nota.into());
        }
    }
    let t = armar_sin_validar(c, a, o)?;
    t.validar()?;
    Ok(t)
}

fn armar_sin_validar(c: &Ctx, a: &App, o: &Tarea) -> Result<Tarea, String> {
    let m = c.m.lock().unwrap();
    let mut destinos = vec![];
    for d in a.get_ed_destinos().iter() {
        destinos.push(if d.nube {
            Destino::Nube {
                id: d.id.into(), carpeta: d.carpeta.trim().into(),
                cuenta: m.config.cuentas.get(d.cuenta.max(-1) as usize).map(|x| x.id.clone()).unwrap_or_default(),
            }
        } else {
            // Si el disco no está conectado al guardar, se conserva cómo reconocerlo.
            let volumen = o.destinos.iter().find_map(|x| match x {
                Destino::Ruta { id, ruta, volumen, .. } if *id == d.id.as_str() && *ruta == d.ruta.trim() => volumen.clone(),
                _ => None,
            });
            let red = es_red(&d.ruta);
            Destino::Ruta {
                id: d.id.into(), ruta: d.ruta.trim().into(), volumen,
                usuario: if red { d.usuario.trim().into() } else { String::new() }, clave: if red { d.clave.into() } else { String::new() },
            }
        });
    }
    Ok(Tarea {
        nombre: a.get_ed_nombre().trim().into(),
        activa: a.get_ed_activa(),
        origen: plataforma::ruta_real(a.get_ed_origen().trim()),
        excluir: a.get_ed_excluir().split([';', ',']).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
        modo: if a.get_ed_cambios() { Modo::Cambios } else { Modo::Todo },
        formato: [Formato::Zip, Formato::SieteZ, Formato::Rar][a.get_ed_formato().clamp(0, 2) as usize],
        clave: if !a.get_ed_cifrar() { String::new() } else if a.get_ed_clave().is_empty() { o.clave.clone() } else { a.get_ed_clave().into() },
        destinos,
        horario: match a.get_ed_horario() {
            0 => {
                let mut dias = [false; 7];
                a.get_ed_dias().iter().zip(&mut dias).for_each(|(x, d)| *d = x);
                Horario::Dias { dias, hora: a.get_ed_hora().trim().into() }
            }
            1 => Horario::Horas { cada: numero(&a.get_ed_cada()) },
            _ => Horario::Disco,
        },
        guardar: Guardar { todas: a.get_ed_todas(), diarias: numero(&a.get_ed_diarias()), semanales: numero(&a.get_ed_semanales()), mensuales: numero(&a.get_ed_mensuales()) },
        ..o.clone()
    })
}
