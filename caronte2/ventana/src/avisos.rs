//! Avisos de Windows: solo lo que pide hacer algo.

use nucleo::historial::{Ejecucion, Resultado};

pub fn de(e: &Ejecucion) {
    let (titulo, texto) = match e.resultado {
        Resultado::Error => (format!("{} no se copió", e.nombre), e.mensaje.clone()),
        Resultado::ConAvisos => (format!("{}: copia con avisos", e.nombre), e.mensaje.clone()),
        Resultado::EsperaDisco => (e.mensaje.clone(), format!("Falta para completar la copia de {}.", e.nombre)),
        Resultado::Correcta if !e.retirar.is_empty() => {
            (format!("Ya puede retirar {}", nucleo::texto::lista(&e.retirar)), format!("{} quedó copiada y verificada.", e.nombre))
        }
        _ => return,
    };
    mostrar(&titulo, &texto);
}

#[cfg(windows)]
pub fn mostrar(titulo: &str, texto: &str) {
    use tauri_winrt_notification::Toast;
    // El identificador lo registra el instalador; sin él, Windows no muestra el aviso.
    let _ = Toast::new("CaronteSync.Ventana").title(titulo).text1(texto).show();
}

#[cfg(not(windows))]
pub fn mostrar(titulo: &str, texto: &str) {
    eprintln!("AVISO: {titulo} / {texto}");
}
