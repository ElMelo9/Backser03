//! La ventana de CaronteSync. No hace copias: muestra y configura lo que hace el servicio.
#![windows_subsystem = "windows"]

mod ajustes;
mod avisos;
mod editor;
mod historia;
mod inicio;
mod sistema;
#[cfg(windows)]
mod bandeja;
#[cfg(windows)]
mod icono;

use nucleo::error::R;
use nucleo::modelo::Config;
use nucleo::protocolo::{pedir, EstadoGeneral, Peticion, Respuesta};
use slint::{ComponentHandle, Weak};
use std::sync::{Arc, Mutex};
use std::time::Duration;

slint::include_modules!();

/// Lo último que dijo el servicio.
#[derive(Default)]
pub struct Memoria {
    pub config: Config,
    pub estado: Option<EstadoGeneral>,
    pub historial: Vec<nucleo::historial::Ejecucion>,
    pub visibles: Vec<usize>,
    pub chats: Vec<(String, String)>,
}

#[derive(Clone)]
pub struct Ctx {
    pub v: Weak<Principal>,
    pub p: Weak<Panel>,
    pub m: Arc<Mutex<Memoria>>,
}

impl Ctx {
    /// Ejecuta algo lento fuera de la ventana y vuelve a ella con el resultado.
    pub fn aparte<T: Send + 'static>(&self, f: impl FnOnce() -> T + Send + 'static, luego: impl FnOnce(&Ctx, &Principal, T) + Send + 'static) {
        let c = self.clone();
        std::thread::spawn(move || {
            let r = f();
            let c2 = c.clone();
            let _ = c.v.upgrade_in_event_loop(move |v| luego(&c2, &v, r));
        });
    }

    /// Pide algo al servicio; si falla, lo muestra.
    pub fn pedir(&self, p: Peticion, luego: impl FnOnce(&Ctx, &Principal, Respuesta) + Send + 'static) {
        self.aparte(move || pedir(&p), move |c, v, r| match r {
            Ok(r) => luego(c, v, r),
            Err(e) => avisar(v, &e.to_string(), true),
        });
    }

    /// Relee la configuración y refresca lo que depende de ella.
    pub fn recargar(&self) {
        self.aparte(|| pedir(&Peticion::Config), |c, v, r| {
            if let Ok(Respuesta::Config(x)) = r {
                c.m.lock().unwrap().config = *x;
                ajustes::mostrar(c, v);
                historia::mostrar(c, v);
            }
        });
    }
}

/// Mensaje breve abajo de la ventana.
pub fn avisar(v: &Principal, texto: &str, error: bool) {
    let a = v.global::<App>();
    a.set_aviso(texto.into());
    a.set_aviso_color(if error { 2 } else { 0 });
    let (w, texto) = (v.as_weak(), texto.to_string());
    slint::Timer::single_shot(Duration::from_secs(if error { 9 } else { 4 }), move || {
        if let Some(v) = w.upgrade() {
            let a = v.global::<App>();
            if a.get_aviso() == texto {
                a.set_aviso("".into());
            }
        }
    });
}

/// La configuración y el estado se comparten entre la ventana y el resumen: cada una tiene su App.
fn iniciar() -> Result<(), slint::PlatformError> {
    let oculta = std::env::args().any(|a| a == "--bandeja");
    let v = Principal::new()?;
    let p = Panel::new()?;
    let c = Ctx { v: v.as_weak(), p: p.as_weak(), m: Arc::default() };
    v.global::<App>().set_version(nucleo::VERSION.into());
    inicio::conectar(&c, &v, &p);
    editor::conectar(&c, &v);
    historia::conectar(&c, &v);
    ajustes::conectar(&c, &v);

    #[cfg(windows)]
    let bandeja = bandeja::Bandeja::crear(&c);
    #[cfg(windows)]
    let con_icono = bandeja.is_some();
    #[cfg(not(windows))]
    let con_icono = false;

    v.window().on_close_requested(move || {
        if !con_icono {
            let _ = slint::quit_event_loop();
        }
        slint::CloseRequestResponse::HideWindow
    });
    sistema::escuchar_otra_instancia(v.as_weak());
    if !oculta || !con_icono {
        v.show()?;
    }
    vigilar(c.clone());
    #[cfg(debug_assertions)]
    if let Some(pagina) = std::env::var("CARONTE_PAGINA").ok().filter(|p| !p.is_empty()) {
        v.global::<App>().set_pagina(pagina.into());
    }
    slint::run_event_loop_until_quit()
}

/// Pregunta el estado al servicio cada segundo.
fn vigilar(c: Ctx) {
    std::thread::spawn(move || {
        let mut antes: Option<u64> = None;
        let mut revision = 0;
        loop {
            let r: R<Respuesta> = pedir(&Peticion::Estado);
            let (estado, problema) = match r {
                Ok(Respuesta::Estado(e)) => (Some(*e), String::new()),
                Ok(_) => (None, "El servicio es de otra versión. Vuelva a instalar CaronteSync.".into()),
                Err(e) => (None, e.to_string()),
            };
            let nueva = estado.as_ref().map_or(0, |e| e.revision);
            if nueva != 0 && nueva != revision {
                c.recargar();
            }
            revision = nueva;
            if let Some(e) = &estado {
                if antes != Some(e.terminadas) {
                    if let Ok(Respuesta::Historial(h)) = pedir(&Peticion::Historial { limite: 1000 }) {
                        // Al abrir no se avisa de copias viejas.
                        if antes.is_some_and(|a| a < e.terminadas) {
                            let n = (e.terminadas - antes.unwrap()) as usize;
                            h.iter().take(n).for_each(avisos::de);
                        }
                        c.m.lock().unwrap().historial = h;
                        let c2 = c.clone();
                        let _ = c.v.upgrade_in_event_loop(move |v| historia::mostrar(&c2, &v));
                    }
                    antes = Some(e.terminadas);
                }
            }
            c.m.lock().unwrap().estado = estado;
            let c2 = c.clone();
            if c.v.upgrade_in_event_loop(move |v| inicio::mostrar(&c2, &v, &problema)).is_err() {
                return;
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    });
}

fn main() {
    if sistema::ya_abierta() {
        return;
    }
    if std::env::var_os("SLINT_BACKEND").is_none() {
        std::env::set_var("SLINT_BACKEND", "winit-software");
    }
    if let Err(e) = iniciar() {
        rfd::MessageDialog::new().set_title("CaronteSync").set_level(rfd::MessageLevel::Error)
            .set_description(format!("No se pudo abrir la ventana: {e}")).show();
    }
}
