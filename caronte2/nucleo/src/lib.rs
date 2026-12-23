//! Núcleo de CaronteSync 2: todo lo que no depende de la ventana.
//! Compila en Windows (donde se usa) y en Linux (donde se prueba casi todo).

mod adelanto;
pub mod comprimir;
pub mod config;
pub mod destino;
pub mod error;
pub mod escaneo;
pub mod externo;
pub mod historial;
pub mod importar;
pub mod modelo;
pub mod motor;
pub mod nube;
pub mod nucleo;
pub mod plataforma;
pub mod programador;
pub mod progreso;
pub mod protocolo;
pub mod retencion;
pub mod telegram;
pub mod texto;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
