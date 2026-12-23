//! Lo que depende de Windows en la ventana.

use crate::Principal;
use slint::{ComponentHandle, Weak};
use std::process::Command;

pub fn mostrar(v: &Principal) {
    let _ = v.show();
    v.window().set_minimized(false);
    traer_al_frente(v);
}

fn traer_al_frente(v: &Principal) {
    use slint::winit_030::WinitWindowAccessor;
    v.window().with_winit_window(|w| w.focus_window());
}

/// Abre la carpeta con la copia seleccionada, o la página de la nube.
pub fn abrir_lugar(lugar: &str) -> Result<(), String> {
    if lugar.starts_with("https://") {
        return abrir(lugar);
    }
    let p = std::path::Path::new(lugar);
    if p.is_file() {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // explorer exige que las comillas vayan justo así
            let _ = Command::new("explorer.exe").raw_arg(format!("/select,\"{lugar}\"")).spawn();
            return Ok(());
        }
        #[cfg(not(windows))]
        return abrir(&p.parent().unwrap().to_string_lossy());
    }
    match p.parent().filter(|d| d.is_dir()) {
        Some(d) => abrir(&d.to_string_lossy()).and(Err("Esa copia ya no está: se borró al hacer lugar para otras, o se movió.".into())),
        None => Err("No se puede abrir la carpeta. ¿Está conectado el disco?".into()),
    }
}

#[cfg(windows)]
pub fn abrir(que: &str) -> Result<(), String> {
    ejecutar(que, "", "open")
}

#[cfg(not(windows))]
pub fn abrir(que: &str) -> Result<(), String> {
    Command::new("xdg-open").arg(que).spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[cfg(windows)]
fn ejecutar(que: &str, argumentos: &str, verbo: &str) -> Result<(), String> {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::{SW_HIDE, SW_SHOWNORMAL}};
    // Con «runas» se ejecuta el servicio, que es de consola: sin ventana negra.
    let ver = if verbo == "runas" { SW_HIDE } else { SW_SHOWNORMAL };
    let r = unsafe { ShellExecuteW(None, &HSTRING::from(verbo), &HSTRING::from(que), &HSTRING::from(argumentos), PCWSTR::null(), ver) };
    if r.0 as usize > 32 { Ok(()) } else { Err("Windows no lo permitió.".into()) }
}

/// Pide permiso de administrador y (re)instala el servicio, que además lo arranca.
#[cfg(windows)]
pub fn iniciar_servicio() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?.with_file_name("caronte-servicio.exe");
    ejecutar(&exe.to_string_lossy(), "instalar --avisar", "runas")
}

#[cfg(not(windows))]
pub fn iniciar_servicio() -> Result<(), String> {
    Err("Inicie «caronte-servicio consola».".into())
}

// --- Una sola ventana por sesión ---

#[cfg(windows)]
const EVENTO: &str = "Local\\CaronteSync2.Mostrar";

/// Si ya hay una ventana abierta en esta sesión, le pide que se muestre.
#[cfg(windows)]
pub fn ya_abierta() -> bool {
    use windows::core::HSTRING;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenEventW, SetEvent, EVENT_MODIFY_STATE};
    unsafe {
        let Ok(h) = OpenEventW(EVENT_MODIFY_STATE, false, &HSTRING::from(EVENTO)) else { return false };
        let _ = SetEvent(h);
        let _ = CloseHandle(h);
        true
    }
}

#[cfg(windows)]
pub fn escuchar_otra_instancia(v: Weak<Principal>) {
    use windows::core::HSTRING;
    use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject, INFINITE};
    // Se crea aquí, antes de seguir: la próxima instancia ya debe encontrarlo.
    let Ok(h) = (unsafe { CreateEventW(None, false, false, &HSTRING::from(EVENTO)) }) else { return };
    let h = h.0 as usize;
    std::thread::spawn(move || loop {
        unsafe { WaitForSingleObject(windows::Win32::Foundation::HANDLE(h as _), INFINITE) };
        if v.upgrade_in_event_loop(|v| mostrar(&v)).is_err() {
            return;
        }
    });
}

#[cfg(not(windows))]
pub fn ya_abierta() -> bool {
    false
}

#[cfg(not(windows))]
pub fn escuchar_otra_instancia(_: Weak<Principal>) {}

// --- Animación del icono ---

#[cfg(windows)]
const CLAVE_PROPIA: &str = "Software\\CaronteSync2";

/// Activada, salvo que este usuario la haya apagado.
#[cfg(windows)]
pub fn animar() -> bool {
    use windows::core::HSTRING;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    let (mut v, mut n) = (1u32, 4u32);
    let r = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(CLAVE_PROPIA), &HSTRING::from("Animar"), RRF_RT_REG_DWORD, None, Some(&mut v as *mut _ as _), Some(&mut n))
    };
    r.is_err() || v != 0
}

#[cfg(windows)]
pub fn poner_animar(si: bool) -> Result<(), String> {
    use windows::core::HSTRING;
    use windows::Win32::System::Registry::{RegSetKeyValueW, HKEY_CURRENT_USER, REG_DWORD};
    let v = si as u32;
    let r = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(CLAVE_PROPIA), &HSTRING::from("Animar"), REG_DWORD.0, Some(&v as *const _ as _), 4) };
    crate::bandeja::rehacer();
    r.ok().map_err(|e| e.message())
}

#[cfg(not(windows))]
pub fn animar() -> bool {
    true
}

#[cfg(not(windows))]
pub fn poner_animar(_: bool) -> Result<(), String> {
    Ok(())
}

// --- Icono al iniciar sesión ---

#[cfg(windows)]
const CLAVE_INICIO: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";

#[cfg(windows)]
pub fn al_iniciar() -> bool {
    use windows::core::HSTRING;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
    unsafe { RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(CLAVE_INICIO), &HSTRING::from("CaronteSync"), RRF_RT_REG_SZ, None, None, None) }.is_ok()
}

#[cfg(windows)]
pub fn poner_al_iniciar(si: bool) -> Result<(), String> {
    use windows::core::HSTRING;
    use windows::Win32::System::Registry::{RegDeleteKeyValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};
    let (clave, valor) = (HSTRING::from(CLAVE_INICIO), HSTRING::from("CaronteSync"));
    let r = if si {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut t: Vec<u16> = format!("\"{}\" --bandeja", exe.display()).encode_utf16().collect();
        t.push(0);
        unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &clave, &valor, REG_SZ.0, Some(t.as_ptr() as _), t.len() as u32 * 2) }
    } else {
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &clave, &valor) }
    };
    r.ok().map_err(|e| e.message())
}

#[cfg(not(windows))]
pub fn al_iniciar() -> bool {
    false
}

#[cfg(not(windows))]
pub fn poner_al_iniciar(_: bool) -> Result<(), String> {
    Err("Solo en Windows.".into())
}
