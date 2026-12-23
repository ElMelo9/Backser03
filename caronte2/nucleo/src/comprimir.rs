//! ZIP con reutilización de la copia anterior.
//!
//! Cada archivo dentro de un ZIP va comprimido (y cifrado) por separado. Por eso lo que no
//! cambió se pasa del ZIP anterior al nuevo tal cual, sin volver a leer ni comprimir el
//! original. El resultado es siempre una copia completa.

use crate::adelanto::{Adelanto, Hecho, PEQUENO};
use crate::error::{error, Contexto, Fallo, R};
use crate::escaneo::{modificado, Entrada};
use crate::modelo::Formato;
use crate::progreso::Progreso;
use chrono::TimeZone;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use zip::write::SimpleFileOptions;
use zip::{AesMode, CompressionMethod, ZipArchive, ZipWriter};

/// Qué contiene la última copia: permite saber qué cambió y comprobar el ZIP.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct Manifiesto {
    pub archivo: String,
    pub formato: Formato,
    pub version_clave: u32,
    pub tamano: u64,
    pub archivos: BTreeMap<String, Ficha>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Ficha {
    #[serde(rename = "t")]
    pub tamano: u64,
    #[serde(rename = "m")]
    pub modificado: i64,
    /// SHA-256 del contenido original.
    #[serde(rename = "h")]
    pub huella: String,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Cuenta {
    pub nuevos: usize,
    pub reutilizados: usize,
    pub bytes_originales: u64,
}

pub struct Anterior<'a> {
    pub ruta: &'a Path,
    pub manifiesto: &'a Manifiesto,
}

/// Extensiones que ya vienen comprimidas: volver a hacerlo solo gasta tiempo.
const YA_COMPRIMIDAS: &[&str] = &[
    "zip", "7z", "rar", "gz", "tgz", "bz2", "xz", "zst", "cab", "jpg", "jpeg", "png", "gif", "webp", "heic", "mp3",
    "m4a", "aac", "ogg", "mp4", "m4v", "mov", "avi", "mkv", "wmv", "docx", "xlsx", "pptx", "msi", "apk",
];

pub(crate) fn opciones(rel: &str, tamano: u64, modificado: i64, clave: &str) -> SimpleFileOptions {
    let ext = rel.rsplit_once('.').map(|x| x.1.to_lowercase()).unwrap_or_default();
    let metodo = if YA_COMPRIMIDAS.contains(&ext.as_str()) { CompressionMethod::Stored } else { CompressionMethod::Deflated };
    let mut o = SimpleFileOptions::default()
        .compression_method(metodo)
        // Margen: un archivo casi de 4 GB puede quedar un poco más grande al «comprimirlo».
        .large_file(tamano > 0xF000_0000);
    if let Some(f) = chrono::Local.timestamp_millis_opt(modificado).single() {
        use chrono::{Datelike, Timelike};
        if let Ok(f) = zip::DateTime::from_date_and_time(
            f.year().clamp(1980, 2107) as u16, f.month() as u8, f.day() as u8,
            f.hour() as u8, f.minute() as u8, f.second().min(59) as u8,
        ) {
            o = o.last_modified_time(f);
        }
    }
    if clave.is_empty() { o } else { o.with_aes_encryption_owned(clave) }
}

/// Evita atar la vida de las opciones a la de la clave.
trait ConClave {
    fn with_aes_encryption_owned(self, clave: &str) -> Self;
}

impl ConClave for SimpleFileOptions {
    fn with_aes_encryption_owned(self, clave: &str) -> Self {
        // Solo se filtra una copia por proceso y clave distinta (unas decenas de bytes).
        use std::sync::Mutex;
        static CLAVES: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
        let mut claves = CLAVES.lock().unwrap();
        let fija = match claves.iter().find(|c| **c == clave) {
            Some(c) => *c,
            None => {
                let c: &'static str = Box::leak(clave.to_string().into_boxed_str());
                claves.push(c);
                c
            }
        };
        self.with_aes_encryption(AesMode::Aes256, fija)
    }
}

/// ¿El archivo está abierto en exclusiva por otro programa?
pub(crate) fn en_uso(e: &io::Error) -> bool {
    cfg!(windows) && matches!(e.raw_os_error(), Some(32) | Some(33))
}

/// Las pruebas simulan aquí un antivirus que demora cada apertura.
#[doc(hidden)]
pub static DEMORA_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub(crate) fn abrir(ruta: &Path) -> io::Result<File> {
    let d = DEMORA_MS.load(std::sync::atomic::Ordering::Relaxed);
    if d > 0 {
        std::thread::sleep(std::time::Duration::from_millis(d));
    }
    File::open(ruta)
}

type Instantanea<'a> = dyn FnMut() -> R<PathBuf> + 'a;

/// Crea `destino`. `instantanea` se llama, como mucho una vez, si hay archivos en uso:
/// devuelve la ruta de una foto del disco equivalente a la carpeta de origen.
pub fn crear_zip(
    entradas: &[Entrada],
    destino: &Path,
    anterior: Option<Anterior>,
    clave: &str,
    instantanea: &mut Instantanea,
    progreso: &Progreso,
    avisos: &mut Vec<String>,
) -> R<(Manifiesto, Cuenta)> {
    let mut viejo = anterior.and_then(|a| match File::open(a.ruta).map_err(Fallo::from)
        .and_then(|f| ZipArchive::new(BufReader::with_capacity(1 << 16, f)).map_err(Fallo::from))
    {
        Ok(z) => Some((z, a.manifiesto)),
        Err(e) => {
            log::warn!("No se puede usar la copia anterior {}: {e}. Se comprime todo.", a.ruta.display());
            None
        }
    });
    let salida = File::create(destino).con(|| format!("No se puede crear {}", destino.display()))?;
    let mut zip = ZipWriter::new(BufWriter::with_capacity(1 << 20, salida));
    let mut m = Manifiesto { formato: Formato::Zip, ..Default::default() };
    let mut cuenta = Cuenta::default();
    let mut ocupados = vec![];

    // Lo que sigue igual se pasa de la copia anterior; lo demás hay que leerlo.
    let igual = |e: &Entrada, viejo: &Option<(ZipArchive<BufReader<File>>, &Manifiesto)>| -> Option<Ficha> {
        let (z, mv) = viejo.as_ref()?;
        let f = mv.archivos.get(&e.rel).filter(|f| f.tamano == e.tamano && f.modificado == e.modificado)?;
        z.index_for_name(&e.rel).map(|_| f.clone())
    };
    let pequenos: Vec<&Entrada> = entradas.iter()
        .filter(|e| !e.carpeta && e.tamano <= PEQUENO && igual(e, &viejo).is_none()).collect();
    let adelanto = Adelanto::nuevo(pequenos, clave, progreso);
    std::thread::scope(|s| -> R<()> {
        let _cierre = adelanto.empezar(s);
        let mut pedidos = 0;
        for e in entradas {
            progreso.comprobar()?;
            if e.carpeta {
                zip.add_directory(e.rel.as_str(), opciones(&e.rel, 0, e.modificado, "")).con(|| e.rel.clone())?;
                continue;
            }
            let ficha = igual(e, &viejo);
            if ficha.is_none() && e.tamano <= PEQUENO {
                pedidos += 1;
                match adelanto.recoger(pedidos - 1)? {
                    Hecho::Listo { zip: uno, ficha, aviso } => {
                        let mut uno = ZipArchive::new(io::Cursor::new(uno))?;
                        zip.raw_copy_file(uno.by_index_raw(0)?).con(|| e.rel.clone())?;
                        cuenta.nuevos += 1;
                        cuenta.bytes_originales += ficha.tamano;
                        m.archivos.insert(e.rel.clone(), ficha);
                        avisos.extend(aviso);
                    }
                    Hecho::Ocupado => ocupados.push(e),
                    Hecho::Aviso(a) => avisos.push(a),
                    Hecho::Fallo(f) => return Err(f),
                }
                continue;
            }
            if let (Some(ficha), Some((z, _))) = (ficha, &mut viejo) {
                if pasar(z, &mut zip, &e.rel, ficha.tamano)? {
                    m.archivos.insert(e.rel.clone(), ficha);
                    cuenta.reutilizados += 1;
                    cuenta.bytes_originales += e.tamano;
                    progreso.sumar(e.tamano);
                    continue;
                }
            }
            match abrir(&e.ruta) {
                Ok(f) => agregar(&mut zip, &mut m, &mut cuenta, e, f, clave, progreso, avisos)?,
                Err(x) if en_uso(&x) => ocupados.push(e),
                Err(x) => {
                    avisos.push(format!("{}: {x}", e.rel));
                    progreso.sumar(e.tamano);
                }
            }
        }
        Ok(())
    })?;

    if !ocupados.is_empty() {
        let foto = instantanea();
        if let Err(e) = &foto {
            log::warn!("No se pudo crear la instantánea del disco: {e}");
        }
        for e in ocupados {
            let abierto = foto.as_ref().ok().and_then(|raiz| File::open(raiz.join(e.rel.replace('/', "\\"))).ok());
            if let Some(f) = abierto {
                agregar(&mut zip, &mut m, &mut cuenta, e, f, clave, progreso, avisos)?;
                continue;
            }
            // Mejor la versión anterior que nada, pero avisando.
            let previa = viejo.as_ref().and_then(|(_, mv)| mv.archivos.get(&e.rel).cloned());
            if let (Some(ficha), Some((z, _))) = (previa, &mut viejo) {
                if pasar(z, &mut zip, &e.rel, ficha.tamano)? {
                    cuenta.reutilizados += 1;
                    cuenta.bytes_originales += ficha.tamano;
                    m.archivos.insert(e.rel.clone(), ficha);
                    avisos.push(format!("{}: está en uso; se conservó la versión de la copia anterior", e.rel));
                    progreso.sumar(e.tamano);
                    continue;
                }
            }
            avisos.push(format!("{}: está en uso por otro programa y no se copió", e.rel));
            progreso.sumar(e.tamano);
        }
    }

    let archivo = zip.finish()?.into_inner().map_err(|e| Fallo::from(e.into_error()))?;
    archivo.sync_all()?;
    m.tamano = archivo.metadata()?.len();
    Ok((m, cuenta))
}

/// Pasa un archivo ya comprimido del ZIP anterior al nuevo. false = hay que leer el original.
fn pasar<W: Write + io::Seek>(
    viejo: &mut ZipArchive<BufReader<File>>, nuevo: &mut ZipWriter<W>, rel: &str, tamano: u64,
) -> R<bool> {
    let Some(i) = viejo.index_for_name(rel) else { return Ok(false) };
    let Ok(f) = viejo.by_index_raw(i) else { return Ok(false) };
    if f.size() != tamano {
        return Ok(false);
    }
    nuevo.raw_copy_file(f).con(|| format!("{rel} (de la copia anterior)"))?;
    Ok(true)
}

#[allow(clippy::too_many_arguments)]
fn agregar<W: Write + io::Seek>(
    zip: &mut ZipWriter<W>, m: &mut Manifiesto, cuenta: &mut Cuenta, e: &Entrada, f: File, clave: &str,
    progreso: &Progreso, avisos: &mut Vec<String>,
) -> R<()> {
    zip.start_file(e.rel.as_str(), opciones(&e.rel, e.tamano, e.modificado, clave)).con(|| e.rel.clone())?;
    match leer_y_escribir(&f, e, zip, progreso)? {
        Leido::Error(x) => {
            // Error de lectura a mitad de un archivo: se descarta ese archivo, no la copia.
            zip.abort_file()?;
            avisos.push(format!("{}: {x}", e.rel));
        }
        Leido::Bien { tamano, huella, cambio } => {
            let (modificado, aviso) = fecha_para_anotar(e, cambio);
            avisos.extend(aviso);
            m.archivos.insert(e.rel.clone(), Ficha { tamano, modificado, huella });
            cuenta.nuevos += 1;
            cuenta.bytes_originales += tamano;
        }
    }
    Ok(())
}

pub(crate) enum Leido {
    /// `cambio`: alguien lo modificó mientras se leía.
    Bien { tamano: u64, huella: String, cambio: bool },
    /// No se pudo leer el original.
    Error(Fallo),
}

/// Lee un archivo, calcula su huella y lo escribe. Err = no se pudo escribir, o se detuvo.
pub(crate) fn leer_y_escribir(f: &File, e: &Entrada, salida: &mut impl Write, progreso: &Progreso) -> R<Leido> {
    // take: si el archivo crece mientras se lee (un registro), se guarda hasta donde medía al abrirlo.
    // Se pregunta al archivo y no a la lista de la carpeta, que en Windows puede estar atrasada.
    let antes = f.metadata().map(|x| (x.len(), modificado(&x))).unwrap_or((e.tamano, e.modificado));
    let mut lector = progreso.leer(f).take(antes.0);
    let mut suma = Sha256::new();
    let mut bloque = vec![0u8; (e.tamano as usize).clamp(1, 1 << 18)];
    let mut leido = 0;
    loop {
        let n = match lector.read(&mut bloque) {
            Ok(0) => break,
            Ok(n) => n,
            Err(x) if x.kind() == io::ErrorKind::Interrupted => continue,
            Err(x) => match Fallo::from(x) {
                Fallo::Detenido => return Err(Fallo::Detenido),
                x => return Ok(Leido::Error(x)),
            },
        };
        suma.update(&bloque[..n]);
        salida.write_all(&bloque[..n]).con(|| "No se pudo escribir la copia".into())?;
        leido += n as u64;
    }
    let despues = f.metadata().map(|x| (x.len(), modificado(&x))).unwrap_or(antes);
    Ok(Leido::Bien { tamano: leido, huella: hex(&suma.finalize()), cambio: leido != antes.0 || despues != antes })
}

/// La fecha que se anota. Si el archivo cambió mientras se leía, una que no va a coincidir:
/// así la próxima copia lo vuelve a leer.
pub(crate) fn fecha_para_anotar(e: &Entrada, cambio: bool) -> (i64, Option<String>) {
    if cambio {
        (i64::MIN, Some(format!("{}: cambió mientras se copiaba; se volverá a copiar la próxima vez", e.rel)))
    } else {
        (e.modificado, None)
    }
}

/// Descomprime el ZIP entero y compara cada archivo con la huella del original.
pub fn verificar_zip(ruta: &Path, m: &Manifiesto, clave: &str, progreso: &Progreso) -> R<()> {
    let mut z = ZipArchive::new(BufReader::with_capacity(1 << 16, File::open(ruta)?))?;
    let mut vistos = 0;
    let mut bloque = vec![0u8; 1 << 18];
    for i in 0..z.len() {
        progreso.comprobar()?;
        let f = if clave.is_empty() { z.by_index(i) } else { z.by_index_decrypt(i, clave.as_bytes()) }?;
        if f.is_dir() {
            continue;
        }
        let nombre = f.name()?.to_string();
        let Some(ficha) = m.archivos.get(&nombre) else { return error(format!("{nombre}: sobra en la copia")) };
        let mut lector = progreso.leer(f);
        let mut suma = Sha256::new();
        let mut leido = 0u64;
        loop {
            let n = lector.read(&mut bloque).con(|| nombre.clone())?;
            if n == 0 {
                break;
            }
            leido += n as u64;
            suma.update(&bloque[..n]);
        }
        if leido != ficha.tamano || hex(&suma.finalize()) != ficha.huella {
            return error(format!("{nombre}: el contenido no es igual al original"));
        }
        vistos += 1;
    }
    if vistos != m.archivos.len() {
        return error(format!("faltan {} archivos en la copia", m.archivos.len() - vistos));
    }
    Ok(())
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}
