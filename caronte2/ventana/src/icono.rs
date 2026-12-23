//! Icono junto al reloj, directo con Windows: imagen, texto, clics y avisos.

use std::cell::RefCell;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const MENSAJE: u32 = WM_APP + 1;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Evento {
    /// Clic, con la posición del ratón.
    Clic(i32, i32),
    Doble,
}

type Atender = Box<dyn Fn(Evento) + Send + Sync>;
static ATENDER: OnceLock<Atender> = OnceLock::new();
static VENTANA: AtomicIsize = AtomicIsize::new(0);
/// Mensaje que manda Windows cuando se reinicia el Explorador: hay que volver a poner el icono.
static BARRA_CREADA: AtomicU32 = AtomicU32::new(0);
/// Lo último que se mostró, para volver a ponerlo: (icono, texto).
static ACTUAL: Mutex<(isize, String)> = Mutex::new((0, String::new()));

thread_local! {
    static CARGADOS: RefCell<Vec<(&'static [u8], HICON)>> = const { RefCell::new(Vec::new()) };
}

fn ventana() -> HWND {
    HWND(VENTANA.load(Ordering::Relaxed) as _)
}

fn copiar(destino: &mut [u16], texto: &str) {
    let mut n = 0;
    for c in texto.chars() {
        let mut b = [0u16; 2];
        let u = c.encode_utf16(&mut b);
        if n + u.len() >= destino.len() {
            break;
        }
        destino[n..n + u.len()].copy_from_slice(u);
        n += u.len();
    }
}

fn datos() -> NOTIFYICONDATAW {
    let g = ACTUAL.lock().unwrap();
    let mut d = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: ventana(), uID: 1, uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: MENSAJE, hIcon: HICON(g.0 as _), ..Default::default()
    };
    copiar(&mut d.szTip, &g.1);
    d
}

/// Pone el icono. Debe llamarse desde el hilo de la ventana, que es el que atiende sus mensajes.
pub fn crear(png: &'static [u8], texto: &str, atender: impl Fn(Evento) + Send + Sync + 'static) -> bool {
    unsafe {
        let Ok(modulo) = GetModuleHandleW(None) else { return false };
        let clase = WNDCLASSW { lpfnWndProc: Some(procedimiento), hInstance: modulo.into(), lpszClassName: w!("CaronteSync2.Icono"), ..Default::default() };
        RegisterClassW(&clase);
        BARRA_CREADA.store(RegisterWindowMessageW(w!("TaskbarCreated")), Ordering::Relaxed);
        // Una ventana común y oculta: las de «solo mensajes» no reciben el aviso de barra creada.
        let Ok(h) = CreateWindowExW(WS_EX_TOOLWINDOW, w!("CaronteSync2.Icono"), PCWSTR::null(), WS_POPUP, 0, 0, 0, 0, None, None, Some(modulo.into()), None) else { return false };
        VENTANA.store(h.0 as isize, Ordering::Relaxed);
    }
    let _ = ATENDER.set(Box::new(atender));
    *ACTUAL.lock().unwrap() = (cargar(png).0 as isize, texto.into());
    // Al iniciar sesión la barra puede no estar lista todavía; TaskbarCreated llega después.
    unsafe { Shell_NotifyIconW(NIM_ADD, &datos()) }.as_bool()
}

fn cargar(png: &'static [u8]) -> HICON {
    CARGADOS.with(|c| {
        let mut c = c.borrow_mut();
        if let Some(x) = c.iter().find(|x| std::ptr::eq(x.0, png)) {
            return x.1;
        }
        let i = unsafe { CreateIconFromResourceEx(png, true, 0x0003_0000, 0, 0, LR_DEFAULTCOLOR) }.unwrap_or_default();
        c.push((png, i));
        i
    })
}

/// Tamaño de los iconos pequeños según la escala de la pantalla.
pub fn tamano() -> i32 {
    unsafe { GetSystemMetrics(SM_CXSMICON) }
}

pub fn poner(png: &'static [u8], texto: Option<&str>) {
    {
        let mut g = ACTUAL.lock().unwrap();
        g.0 = cargar(png).0 as isize;
        if let Some(t) = texto {
            g.1 = t.into();
        }
    }
    unsafe { let _ = Shell_NotifyIconW(NIM_MODIFY, &datos()); }
}

/// Aviso de Windows. Se puede llamar desde cualquier hilo.
pub fn avisar(titulo: &str, texto: &str) {
    let mut d = datos();
    d.uFlags = NIF_INFO;
    d.dwInfoFlags = NIIF_USER;
    d.hBalloonIcon = d.hIcon;
    copiar(&mut d.szInfoTitle, titulo);
    copiar(&mut d.szInfo, if texto.is_empty() { " " } else { texto });
    unsafe { let _ = Shell_NotifyIconW(NIM_MODIFY, &d); }
}

pub fn quitar() {
    unsafe { let _ = Shell_NotifyIconW(NIM_DELETE, &datos()); }
}

extern "system" fn procedimiento(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if m == MENSAJE {
        let e = match l.0 as u32 {
            WM_LBUTTONUP | WM_RBUTTONUP => {
                let mut p = POINT::default();
                let _ = unsafe { GetCursorPos(&mut p) };
                Some(Evento::Clic(p.x, p.y))
            }
            WM_LBUTTONDBLCLK | NIN_BALLOONUSERCLICK => Some(Evento::Doble),
            _ => None,
        };
        if let (Some(e), Some(f)) = (e, ATENDER.get()) {
            f(e);
        }
        return LRESULT(0);
    }
    if m != 0 && m == BARRA_CREADA.load(Ordering::Relaxed) {
        unsafe { let _ = Shell_NotifyIconW(NIM_ADD, &datos()); }
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(h, m, w, l) }
}
