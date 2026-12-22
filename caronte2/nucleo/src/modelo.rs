//! Lo que el usuario configura.

use serde::{Deserialize, Serialize};

/// Lo que ve la ventana en lugar de una clave guardada. Si vuelve igual, no se cambia.
pub const SIN_CAMBIOS: &str = "\u{1}guardada\u{1}";

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct Config {
    pub tareas: Vec<Tarea>,
    pub cuentas: Vec<Cuenta>,
    pub telegram: Telegram,
    pub ajustes: Ajustes,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum Modo {
    /// Comprime lo nuevo y lo modificado; lo demás lo toma de la copia anterior.
    #[default]
    Cambios,
    Todo,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum Formato {
    #[default]
    Zip,
    SieteZ,
    Rar,
}

impl Formato {
    pub fn extension(self) -> &'static str {
        match self {
            Formato::Zip => "zip",
            Formato::SieteZ => "7z",
            Formato::Rar => "rar",
        }
    }

    pub fn nombre(self) -> &'static str {
        match self {
            Formato::Zip => "ZIP",
            Formato::SieteZ => "7z",
            Formato::Rar => "RAR",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Tarea {
    pub id: String,
    pub nombre: String,
    pub activa: bool,
    pub origen: String,
    pub excluir: Vec<String>,
    pub modo: Modo,
    pub formato: Formato,
    /// Vacía = sin clave.
    pub clave: String,
    /// Cambia cuando cambia la clave: la copia anterior ya no se puede reutilizar.
    pub version_clave: u32,
    pub destinos: Vec<Destino>,
    pub horario: Horario,
    pub guardar: Guardar,
}

impl Default for Tarea {
    fn default() -> Self {
        Tarea {
            id: String::new(),
            nombre: String::new(),
            activa: true,
            origen: String::new(),
            excluir: vec!["*.tmp".into(), "~$*".into()],
            modo: Modo::Cambios,
            formato: Formato::Zip,
            clave: String::new(),
            version_clave: 0,
            destinos: vec![],
            horario: Horario::default(),
            guardar: Guardar::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "tipo")]
pub enum Destino {
    Ruta {
        id: String,
        ruta: String,
        /// Identifica el disco aunque Windows le cambie la letra.
        #[serde(default)]
        volumen: Option<Volumen>,
        #[serde(default)]
        usuario: String,
        #[serde(default)]
        clave: String,
    },
    Nube { id: String, cuenta: String, carpeta: String },
}

impl Destino {
    pub fn id(&self) -> &str {
        match self {
            Destino::Ruta { id, .. } | Destino::Nube { id, .. } => id,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Volumen {
    pub serie: u32,
    pub etiqueta: String,
    pub externo: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "tipo")]
pub enum Horario {
    /// `dias` empieza en lunes; `hora` es "HH:MM".
    Dias { dias: [bool; 7], hora: String },
    Horas { cada: u32 },
    Disco,
}

impl Default for Horario {
    fn default() -> Self {
        Horario::Dias { dias: [true, true, true, true, true, false, false], hora: "20:00".into() }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Guardar {
    pub todas: bool,
    pub diarias: u32,
    pub semanales: u32,
    pub mensuales: u32,
}

impl Default for Guardar {
    fn default() -> Self {
        Guardar { todas: false, diarias: 7, semanales: 4, mensuales: 0 }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum Servicio {
    #[default]
    Dropbox,
    GoogleDrive,
}

impl Servicio {
    pub fn nombre(self) -> &'static str {
        match self {
            Servicio::Dropbox => "Dropbox",
            Servicio::GoogleDrive => "Google Drive",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Cuenta {
    pub id: String,
    pub servicio: Servicio,
    /// Nombre o correo de la cuenta, para reconocerla.
    pub titular: String,
    pub app_id: String,
    pub app_secreto: String,
    pub permiso: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Telegram {
    pub token: String,
    pub chat_id: String,
    pub chat_nombre: String,
    pub errores: bool,
    pub atrasos: bool,
    pub disco: bool,
    pub resumen_diario: bool,
    pub cada_copia: bool,
}

impl Default for Telegram {
    fn default() -> Self {
        Telegram {
            token: String::new(),
            chat_id: String::new(),
            chat_nombre: String::new(),
            errores: true,
            atrasos: true,
            disco: true,
            resumen_diario: true,
            cada_copia: false,
        }
    }
}

impl Telegram {
    pub fn listo(&self) -> bool {
        !self.token.is_empty() && !self.chat_id.is_empty()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Ajustes {
    pub limitar_subida: bool,
    pub limite_mbps: u32,
    /// Vacía = la carpeta de datos del programa.
    pub carpeta_temporal: String,
}

impl Default for Ajustes {
    fn default() -> Self {
        Ajustes { limitar_subida: false, limite_mbps: 10, carpeta_temporal: String::new() }
    }
}

impl Config {
    pub fn tarea(&self, id: &str) -> Option<&Tarea> {
        self.tareas.iter().find(|t| t.id == id)
    }

    pub fn cuenta(&self, id: &str) -> Option<&Cuenta> {
        self.cuentas.iter().find(|c| c.id == id)
    }

    /// Aplica `f` a cada secreto de la configuración.
    pub fn secretos(&mut self, mut f: impl FnMut(&mut String)) {
        for t in &mut self.tareas {
            t.secretos(&mut f);
        }
        for c in &mut self.cuentas {
            f(&mut c.app_secreto);
            f(&mut c.permiso);
        }
        f(&mut self.telegram.token);
    }
}

impl Tarea {
    pub fn secretos(&mut self, mut f: impl FnMut(&mut String)) {
        f(&mut self.clave);
        for d in &mut self.destinos {
            if let Destino::Ruta { clave, .. } = d {
                f(clave);
            }
        }
    }

    /// Comprueba lo que se puede comprobar sin tocar el disco.
    pub fn validar(&self) -> Result<(), String> {
        if self.nombre.trim().is_empty() {
            return Err("Escriba un nombre para la tarea.".into());
        }
        if self.origen.trim().is_empty() {
            return Err("Elija la carpeta que quiere copiar.".into());
        }
        if self.destinos.is_empty() {
            return Err("Agregue al menos un destino.".into());
        }
        for d in &self.destinos {
            match d {
                Destino::Ruta { ruta, .. } => {
                    if ruta.trim().is_empty() {
                        return Err("Hay un destino sin ruta. Elija una carpeta o quítelo.".into());
                    }
                    if misma_ruta(ruta, &self.origen) {
                        return Err("El destino no puede ser la misma carpeta de origen.".into());
                    }
                }
                Destino::Nube { cuenta, .. } if cuenta.is_empty() => {
                    return Err("Elija una cuenta de nube vinculada. Se vinculan en Ajustes.".into());
                }
                _ => {}
            }
        }
        match &self.horario {
            Horario::Dias { dias, hora } => {
                if !dias.contains(&true) {
                    return Err("Marque al menos un día.".into());
                }
                if crate::programador::hora(hora).is_none() {
                    return Err(format!("La hora «{hora}» no es válida. Use el formato 20:00."));
                }
            }
            Horario::Horas { cada } if !(1..=168).contains(cada) => {
                return Err("La copia por horas admite de 1 a 168 horas.".into());
            }
            Horario::Disco if !self.destinos.iter().any(|d| matches!(d, Destino::Ruta { .. })) => {
                return Err("Para copiar al conectar un disco, agregue ese disco como destino.".into());
            }
            _ => {}
        }
        if self.clave != SIN_CAMBIOS {
            clave_valida(self.formato, &self.clave)?;
        }
        let g = &self.guardar;
        if !g.todas && g.diarias + g.semanales + g.mensuales == 0 {
            return Err("Indique cuántas copias guardar, o elija guardarlas todas.".into());
        }
        Ok(())
    }
}

/// 7-Zip y WinRAR interpretan los acentos de una clave de ZIP o RAR según el idioma de Windows:
/// podrían no abrir la copia aunque la clave esté bien escrita. En 7z no hay ese problema.
pub fn clave_valida(formato: Formato, clave: &str) -> Result<(), String> {
    if formato != Formato::SieteZ && !clave.is_ascii() {
        return Err(format!("Para {}, use una clave sin acentos ni ñ: otros programas podrían no abrir la copia.", formato.nombre()));
    }
    if clave.chars().count() > 99 {
        return Err("La clave puede tener hasta 99 caracteres.".into());
    }
    Ok(())
}

fn misma_ruta(a: &str, b: &str) -> bool {
    let n = |s: &str| s.trim().replace('/', "\\").trim_end_matches('\\').to_lowercase();
    n(a) == n(b)
}

pub fn nuevo_id() -> String {
    let mut b = [0u8; 8];
    getrandom::fill(&mut b).expect("el sistema no da números aleatorios");
    b.iter().map(|x| format!("{x:02x}")).collect()
}
