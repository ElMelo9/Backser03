//! Lo que se dicen la ventana y el servicio: una petición y una respuesta en JSON.

use crate::error::{error, Fallo, R};
use crate::historial::{Ejecucion, Resultado};
use crate::modelo::{Ajustes, Config, Servicio, Tarea, Telegram, Volumen};
use crate::progreso::EnCurso;
use chrono::NaiveDateTime;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
pub enum Peticion {
    Estado,
    Config,
    GuardarTarea(Tarea),
    BorrarTarea(String),
    ActivarTarea { id: String, activa: bool },
    GuardarAjustes { telegram: Telegram, ajustes: Ajustes },
    Ejecutar(String),
    Detener,
    /// 0 = quitar la pausa.
    Pausar { minutos: u32 },
    Historial { limite: usize },
    ProbarRuta { ruta: String, usuario: String, clave: String, tarea: String, destino: String },
    IniciarVinculo { servicio: Servicio, app: String, secreto: String },
    CompletarVinculo { codigo: String },
    BorrarCuenta(String),
    EspacioCuenta(String),
    ChatsTelegram { token: String },
    ProbarTelegram { token: String, chat: String },
    /// Carpeta de CaronteSync 1.x.
    Importar1x(String),
    Exportar,
    Cargar(Config),
}

#[derive(Debug, Serialize, Deserialize)]
pub enum Respuesta {
    Hecho,
    Error(String),
    Estado(Box<EstadoGeneral>),
    Config(Box<Config>),
    Historial(Vec<Ejecucion>),
    Ruta(InfoRuta),
    Vinculo { url: String, codigo: String, intervalo: u64 },
    /// El usuario todavía no aceptó en la página de Google.
    Pendiente,
    Cuenta { titular: String, usado: u64, total: Option<u64> },
    Chats(Vec<(String, String)>),
    Texto(String),
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct EstadoGeneral {
    pub version: String,
    pub ahora: Option<NaiveDateTime>,
    pub en_curso: Option<EnCurso>,
    pub en_cola: Vec<String>,
    pub pausa: Option<NaiveDateTime>,
    pub tareas: Vec<EstadoVisible>,
    pub hay_rar: bool,
    /// Cambia cuando termina una copia: la ventana sabe que debe releer el historial.
    pub terminadas: u64,
    /// Cambia con cada cambio de la configuración.
    pub revision: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct EstadoVisible {
    pub id: String,
    pub nombre: String,
    pub origen: String,
    pub destinos: String,
    pub activa: bool,
    pub al_conectar: bool,
    pub proxima: Option<NaiveDateTime>,
    pub ultima: Option<NaiveDateTime>,
    pub ultima_correcta: Option<NaiveDateTime>,
    pub resultado: Option<Resultado>,
    pub mensaje: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct InfoRuta {
    pub existe: bool,
    pub libre: Option<u64>,
    pub total: Option<u64>,
    pub volumen: Option<Volumen>,
}

pub fn pedir(p: &Peticion) -> R<Respuesta> {
    let linea = crate::plataforma::pedir(&serde_json::to_string(p)?).map_err(|e| Fallo::Temporal {
        mensaje: match e.kind() {
            std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused => "El servicio de CaronteSync no está funcionando".into(),
            std::io::ErrorKind::PermissionDenied => "Este usuario no tiene permiso para usar CaronteSync".into(),
            _ => format!("No se pudo hablar con el servicio: {e}"),
        },
        espera: None,
    })?;
    match serde_json::from_str(&linea)? {
        Respuesta::Error(m) => error(m),
        r => Ok(r),
    }
}
