//! Icono junto al reloj: estado, resumen al pulsarlo y animación mientras copia.

use crate::*;
use slint::winit_030::{winit, WinitWindowAccessor};
use slint::{PhysicalPosition, Timer, TimerMode};
use std::cell::RefCell;
use std::time::Instant;
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

macro_rules! cuadro {
    ($n:literal) => {
        include_bytes!(concat!("../iconos/bandeja_", $n, ".png")) as &[u8]
    };
}

const COPIANDO: [&[u8]; 8] = [cuadro!("copiando_0"), cuadro!("copiando_1"), cuadro!("copiando_2"), cuadro!("copiando_3"),
                              cuadro!("copiando_4"), cuadro!("copiando_5"), cuadro!("copiando_6"), cuadro!("copiando_7")];

#[derive(Clone, Copy, PartialEq)]
enum Estado {
    Bien,
    Copiando,
    Espera,
    Error,
    Detenido,
}

pub struct Bandeja;

struct Interno {
    icono: TrayIcon,
    fijos: [Icon; 4],
    copiando: Vec<Icon>,
    estado: Option<Estado>,
    texto: String,
    cuadro: usize,
    reloj: Timer,
}

thread_local! {
    static B: RefCell<Option<Interno>> = const { RefCell::new(None) };
    /// Cuándo se ocultó el resumen: pulsar el icono con el resumen abierto lo cierra, no lo reabre.
    static OCULTO: RefCell<Option<Instant>> = const { RefCell::new(None) };
}

fn leer(b: &[u8]) -> Option<Icon> {
    let mut l = png::Decoder::new(std::io::Cursor::new(b)).read_info().ok()?;
    let mut d = vec![0; l.output_buffer_size()?];
    let i = l.next_frame(&mut d).ok()?;
    d.truncate(i.buffer_size());
    Icon::from_rgba(d, i.width, i.height).ok()
}

impl Bandeja {
    pub fn crear(c: &Ctx) -> Option<Self> {
        let fijos = [leer(cuadro!("bien_0"))?, leer(cuadro!("espera_0"))?, leer(cuadro!("error_0"))?, leer(cuadro!("detenido_0"))?];
        let copiando: Option<Vec<Icon>> = COPIANDO.iter().map(|b| leer(b)).collect();
        let icono = TrayIconBuilder::new().with_tooltip("CaronteSync").with_icon(fijos[0].clone()).build().ok()?;
        B.with(|b| *b.borrow_mut() = Some(Interno { icono, fijos, copiando: copiando?, estado: None, texto: String::new(), cuadro: 0, reloj: Timer::default() }));

        let x = c.clone();
        TrayIconEvent::set_event_handler(Some(move |e| {
            let x = x.clone();
            // Se atiende después, no dentro del aviso de Windows.
            let _ = slint::invoke_from_event_loop(move || match e {
                TrayIconEvent::Click { button: MouseButton::Left | MouseButton::Right, button_state: MouseButtonState::Up, position, .. } => alternar(&x, position.x, position.y),
                TrayIconEvent::DoubleClick { button: MouseButton::Left, .. } => {
                    if let (Some(v), Some(p)) = (x.v.upgrade(), x.p.upgrade()) {
                        let _ = p.hide();
                        sistema::mostrar(&v);
                    }
                }
                _ => {}
            });
        }));
        if let Some(p) = c.p.upgrade() {
            let w = c.p.clone();
            p.window().on_winit_window_event(move |_, e| {
                if matches!(e, winit::event::WindowEvent::Focused(false)) {
                    if let Some(p) = w.upgrade() {
                        OCULTO.with(|o| *o.borrow_mut() = Some(Instant::now()));
                        let _ = p.hide();
                    }
                }
                slint::winit_030::EventResult::Propagate
            });
        }
        Some(Bandeja)
    }
}

/// Muestra el resumen encima del icono, dentro del área libre de la pantalla.
fn alternar(c: &Ctx, x: f64, y: f64) {
    let Some(p) = c.p.upgrade() else { return };
    let reciente = OCULTO.with(|o| o.borrow().is_some_and(|t| t.elapsed() < Duration::from_millis(350)));
    if p.window().is_visible() || reciente {
        let _ = p.hide();
        return;
    }
    if p.show().is_err() {
        return;
    }
    let colocar = move |p: &Panel| {
        let t = p.window().size();
        let (izq, arr, der, aba) = area_libre();
        let px = (x as i32 - t.width as i32 / 2).clamp(izq + 12, (der - t.width as i32 - 12).max(izq + 12));
        let py = if (y as i32) < (arr + aba) / 2 { arr + 12 } else { aba - t.height as i32 - 12 };
        p.window().set_position(PhysicalPosition::new(px, py));
    };
    colocar(&p);
    p.window().with_winit_window(|w: &winit::window::Window| {
        use winit::platform::windows::WindowExtWindows;
        w.set_skip_taskbar(true);
        w.focus_window();
    });
    // El tamaño definitivo se conoce después del primer dibujo.
    let w = c.p.clone();
    Timer::single_shot(Duration::from_millis(30), move || if let Some(p) = w.upgrade() { colocar(&p) });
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
        None => (Estado::Detenido, "CaronteSync: servicio detenido, no se harán copias".to_string()),
        Some(e) => {
            let activas = || filas.iter().filter(|f| f.activa);
            if let Some(x) = &e.en_curso {
                (Estado::Copiando, format!("Copiando {}, {:.0} %", x.nombre, x.porcentaje))
            } else if let Some(f) = activas().find(|f| f.color == 2) {
                (Estado::Error, format!("{} no se copió: {}", f.nombre, f.detalle))
            } else if let Some(f) = activas().find(|f| f.color == 1) {
                (Estado::Espera, format!("{}: {}", f.nombre, if f.detalle.is_empty() { &f.estado } else { &f.detalle }))
            } else {
                let proxima = e.tareas.iter().filter_map(|t| Some((t.proxima?, &t.nombre))).min();
                (Estado::Bien, match (proxima, e.ahora) {
                    (Some((f, n)), Some(a)) => format!("Próxima copia: {n}, {}", nucleo::texto::fecha(f, a)),
                    _ => "CaronteSync".into(),
                })
            }
        }
    };
    B.with(|b| {
        let mut b = b.borrow_mut();
        let Some(b) = b.as_mut() else { return };
        // Windows admite 127 caracteres.
        let texto: String = texto.chars().take(120).collect();
        if b.texto != texto {
            let _ = b.icono.set_tooltip(Some(&texto));
            b.texto = texto;
        }
        if b.estado == Some(estado) {
            return;
        }
        b.estado = Some(estado);
        b.reloj.stop();
        let i = match estado {
            Estado::Bien => 0,
            Estado::Espera => 1,
            Estado::Error => 2,
            Estado::Detenido => 3,
            Estado::Copiando => {
                b.cuadro = 2;
                let _ = b.icono.set_icon(Some(b.copiando[2].clone()));
                // Con las animaciones de Windows desactivadas, la flecha queda quieta.
                if animaciones() {
                    b.reloj.start(TimerMode::Repeated, Duration::from_millis(180), siguiente_cuadro);
                }
                return;
            }
        };
        let _ = b.icono.set_icon(Some(b.fijos[i].clone()));
    });
}

fn siguiente_cuadro() {
    B.with(|b| {
        if let Some(b) = b.borrow_mut().as_mut() {
            b.cuadro = (b.cuadro + 1) % b.copiando.len();
            let _ = b.icono.set_icon(Some(b.copiando[b.cuadro].clone()));
        }
    });
}

fn animaciones() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS};
    let mut si = windows::core::BOOL(1);
    let _ = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut si as *mut _ as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    si.as_bool()
}
