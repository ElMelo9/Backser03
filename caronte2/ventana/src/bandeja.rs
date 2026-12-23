//! Lo que muestra el icono junto al reloj: estado, resumen al pulsarlo y animación al copiar.

use crate::icono::{self, Evento};
use crate::*;
use slint::winit_030::{winit, WinitWindowAccessor};
use slint::{PhysicalPosition, Timer, TimerMode};
use std::cell::RefCell;
use std::time::Instant;

include!(concat!(env!("OUT_DIR"), "/cuadros.rs"));

const CUADROS_COPIANDO: usize = 8;

/// El cuadro del tamaño que usa esta pantalla, o el siguiente más grande.
fn cuadro(estado: &str, i: usize) -> &'static [u8] {
    let n = icono::tamano();
    let mut c: Vec<_> = CUADROS.iter().filter(|c| c.0 == estado && c.1 == i).collect();
    c.sort_by_key(|c| c.2);
    c.iter().find(|c| c.2 >= n).or(c.last()).map_or(&[], |c| c.3)
}

pub struct Bandeja;

#[derive(Default)]
struct Interno {
    estado: &'static str,
    texto: String,
    cuadro: usize,
    reloj: Timer,
    /// Cuándo se ocultó el resumen: pulsar el icono con el resumen abierto lo cierra, no lo reabre.
    ocultado: Option<Instant>,
    /// Cuándo se mostró: mientras aparece, Windows puede quitarle el foco un instante.
    mostrado: Option<Instant>,
}

thread_local! {
    static B: RefCell<Interno> = RefCell::default();
}

impl Bandeja {
    pub fn crear(c: &Ctx) -> Option<Self> {
        let x = c.clone();
        let atender = move |e: Evento| {
            let x = x.clone();
            // Se atiende después, no dentro del aviso de Windows.
            let _ = slint::invoke_from_event_loop(move || match e {
                Evento::Clic(px, py) => alternar(&x, px, py),
                // Cierra la ventana y el icono. El servicio sigue haciendo las copias.
                Evento::Salir => {
                    let _ = slint::quit_event_loop();
                }
                Evento::Doble => {
                    if let (Some(v), Some(p)) = (x.v.upgrade(), x.p.upgrade()) {
                        let _ = p.hide();
                        sistema::mostrar(&v);
                    }
                }
            });
        };
        if !icono::crear(cuadro("bien", 0), "CaronteSync", atender) {
            eprintln!("La barra de tareas todavía no está lista");
        }
        let p = c.p.upgrade()?;
        let w = c.p.clone();
        p.window().on_winit_window_event(move |_, e| {
            if matches!(e, winit::event::WindowEvent::Focused(false)) {
                let apareciendo = B.with(|b| b.borrow().mostrado.is_some_and(|t| t.elapsed() < Duration::from_millis(500)));
                if let Some(p) = w.upgrade().filter(|p| !apareciendo && p.window().is_visible()) {
                    B.with(|b| b.borrow_mut().ocultado = Some(Instant::now()));
                    let _ = p.hide();
                }
            }
            slint::winit_030::EventResult::Propagate
        });
        Some(Bandeja)
    }
}

impl Drop for Bandeja {
    fn drop(&mut self) {
        icono::quitar();
    }
}

/// Muestra el resumen encima del icono, dentro del área libre de la pantalla.
fn alternar(c: &Ctx, x: i32, y: i32) {
    let Some(p) = c.p.upgrade() else { return };
    let reciente = B.with(|b| b.borrow().ocultado.is_some_and(|t| t.elapsed() < Duration::from_millis(350)));
    if p.window().is_visible() || reciente {
        let _ = p.hide();
        return;
    }
    B.with(|b| b.borrow_mut().mostrado = Some(Instant::now()));
    if p.show().is_err() {
        return;
    }
    let colocar = move |p: &Panel| {
        let t = p.window().size();
        let (izq, arr, der, aba) = area_libre();
        let px = (x - t.width as i32 / 2).clamp(izq + 12, (der - t.width as i32 - 12).max(izq + 12));
        let py = if y < (arr + aba) / 2 { arr + 12 } else { aba - t.height as i32 - 12 };
        p.window().set_position(PhysicalPosition::new(px, py));
    };
    colocar(&p);
    p.window().with_winit_window(|w: &winit::window::Window| {
        use winit::platform::windows::WindowExtWindows;
        w.set_skip_taskbar(true);
        w.focus_window();
    });
    // El tamaño definitivo se conoce después del primer dibujo.
    for ms in [30, 200] {
        let w = c.p.clone();
        Timer::single_shot(Duration::from_millis(ms), move || {
            if let Some(p) = w.upgrade().filter(|p| p.window().is_visible()) {
                colocar(&p);
                p.window().with_winit_window(|w: &winit::window::Window| w.focus_window());
            }
        });
    }
}

fn area_libre() -> (i32, i32, i32, i32) {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETWORKAREA, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS};
    let mut r = RECT::default();
    let _ = unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut r as *mut _ as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    (r.left, r.top, r.right, r.bottom)
}

pub fn actualizar(e: Option<&EstadoGeneral>, filas: &[FilaTarea]) {
    let (estado, texto) = match e {
        None => ("detenido", "CaronteSync: servicio detenido, no se harán copias".to_string()),
        Some(e) => {
            let activas = || filas.iter().filter(|f| f.activa);
            if let Some(x) = &e.en_curso {
                ("copiando", format!("Copiando {}, {:.0} %", x.nombre, x.porcentaje))
            } else if let Some(f) = activas().find(|f| f.color == 2) {
                ("error", format!("{} no se copió: {}", f.nombre, f.detalle))
            } else if let Some(f) = activas().find(|f| f.color == 1) {
                ("espera", format!("{}: {}", f.nombre, if f.detalle.is_empty() { &f.estado } else { &f.detalle }))
            } else {
                let proxima = e.tareas.iter().filter_map(|t| Some((t.proxima?, &t.nombre))).min();
                ("bien", match (proxima, e.ahora) {
                    (Some((f, n)), Some(a)) => format!("Próxima copia: {n}, {}", nucleo::texto::fecha(f, a)),
                    _ => "CaronteSync".into(),
                })
            }
        }
    };
    B.with(|b| {
        let mut b = b.borrow_mut();
        if b.estado == estado && b.texto == texto {
            return;
        }
        if b.estado != estado {
            b.reloj.stop();
            // El cuadro 2 es la flecha centrada: queda fija si se apagó la animación en Ajustes. No se usa
            // el ajuste de Windows: en los servidores y por escritorio remoto viene apagado para todos.
            b.cuadro = if estado == "copiando" { 2 } else { 0 };
            if estado == "copiando" && sistema::animar() {
                b.reloj.start(TimerMode::Repeated, Duration::from_millis(180), siguiente_cuadro);
            }
        }
        b.estado = estado;
        icono::poner(cuadro(estado, b.cuadro), Some(&texto));
        b.texto = texto;
    });
}

fn siguiente_cuadro() {
    B.with(|b| {
        let mut b = b.borrow_mut();
        b.cuadro = (b.cuadro + 1) % CUADROS_COPIANDO;
        icono::poner(cuadro("copiando", b.cuadro), None);
    });
}

/// Al cambiar la opción de animar, para que se note sin esperar a la próxima copia.
pub fn rehacer() {
    B.with(|b| b.borrow_mut().estado = "");
}
