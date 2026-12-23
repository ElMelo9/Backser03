//! Una copia de principio a fin.

use crate::comprimir::{self, Anterior, Cuenta, Manifiesto};
use crate::config::{Copia, EstadoTarea};
use crate::destino::{self, Huellas, Lugar};
use crate::error::{error, Contexto, Fallo, R};
use crate::escaneo::{escanear, Entrada};
use crate::historial::{Ejecucion, Paso, Resultado};
use crate::modelo::{Config, Destino, Formato, Modo, Tarea};
use crate::nube::{self, Limite, Subida};
use crate::plataforma::{self, ConexionRed};
use crate::progreso::Progreso;
use crate::{externo, retencion, texto};
use chrono::NaiveDateTime;
use std::path::{Path, PathBuf};
use std::time::Instant;

pub struct Trabajo<'a> {
    pub config: &'a Config,
    pub tarea: &'a Tarea,
    /// Solo estos destinos (al conectar un disco o reintentar). None = todos.
    pub solo: Option<Vec<String>>,
    /// Con «al conectar el disco», que falte otro disco no es un problema.
    pub tolerar_faltantes: bool,
    pub temporal: PathBuf,
    pub manifiesto: PathBuf,
    pub ahora: NaiveDateTime,
    pub limite: Limite,
}

pub struct Salida {
    pub ejecucion: Ejecucion,
    /// Destinos cuyo disco no está conectado.
    pub faltan: Vec<String>,
    /// Destinos que fallaron y conviene reintentar.
    pub fallaron: Vec<String>,
}

/// Un destino listo para recibir la copia.
struct Listo<'a> {
    destino: &'a Destino,
    nombre: String,
    carpeta: Option<PathBuf>,
}

pub fn nombre_destino(d: &Destino, c: &Config) -> String {
    match d {
        Destino::Ruta { ruta, volumen, .. } => match volumen {
            Some(v) if v.externo && !v.etiqueta.is_empty() => v.etiqueta.clone(),
            _ => ruta.clone(),
        },
        Destino::Nube { cuenta, .. } => c.cuenta(cuenta).map_or("Nube sin vincular".into(), |x| x.servicio.nombre().into()),
    }
}

pub fn ejecutar(t: &Trabajo, estado: &mut EstadoTarea, p: &Progreso) -> Salida {
    let reloj = Instant::now();
    let mut e = Ejecucion {
        tarea: t.tarea.id.clone(),
        nombre: t.tarea.nombre.clone(),
        inicio: t.ahora.format("%Y-%m-%dT%H:%M:%S").to_string(),
        ..Default::default()
    };
    let (mut faltan, mut fallaron) = (vec![], vec![]);
    match copiar(t, estado, p, &mut e, &mut faltan, &mut fallaron) {
        Ok(()) => {}
        Err(Fallo::Detenido) => {
            e.resultado = Resultado::Detenida;
            e.mensaje = "Detenida por el usuario".into();
        }
        Err(x) => {
            e.resultado = Resultado::Error;
            e.mensaje = x.to_string();
            fallaron = destinos(t).map(|d| d.id().to_string()).collect();
        }
    }
    e.segundos = reloj.elapsed().as_secs();
    e.avisos.truncate(200);
    Salida { ejecucion: e, faltan, fallaron }
}

fn destinos<'a>(t: &'a Trabajo) -> impl Iterator<Item = &'a Destino> {
    t.tarea.destinos.iter().filter(|d| t.solo.as_ref().is_none_or(|s| s.iter().any(|x| x == d.id())))
}

fn paso(e: &mut Ejecucion, nombre: impl Into<String>, detalle: impl Into<String>, desde: Instant, bien: bool) {
    e.pasos.push(Paso { nombre: nombre.into(), detalle: detalle.into(), segundos: desde.elapsed().as_secs(), bien });
}

fn copiar(
    t: &Trabajo, estado: &mut EstadoTarea, p: &Progreso, e: &mut Ejecucion, faltan: &mut Vec<String>, fallaron: &mut Vec<String>,
) -> R<()> {
    let tarea = t.tarea;
    p.fase("Preparando", 0, 0.0, 0.0);

    // 1. ¿Qué destinos están disponibles?
    let mut conexiones: Vec<ConexionRed> = vec![];
    let mut listos: Vec<Listo> = vec![];
    let mut sin_disco: Vec<String> = vec![];
    let mut errores: Vec<String> = vec![];
    for d in destinos(t) {
        let nombre = nombre_destino(d, t.config);
        match d {
            Destino::Ruta { id, ruta, volumen, usuario, clave } => {
                match plataforma::conectar_red(ruta, usuario, clave) {
                    Ok(c) => conexiones.push(c),
                    Err(x) => {
                        paso(e, &nombre, x.to_string(), Instant::now(), false);
                        errores.push(x.to_string());
                        fallaron.push(id.clone());
                        continue;
                    }
                }
                match destino::ubicar(ruta, volumen.as_ref()) {
                    Lugar::Listo(c) => listos.push(Listo { destino: d, nombre, carpeta: Some(c) }),
                    Lugar::FaltaDisco(n) if t.tolerar_faltantes => log::info!("{n} no está conectado; se omite."),
                    Lugar::FaltaDisco(n) => {
                        faltan.push(id.clone());
                        sin_disco.push(n);
                    }
                }
            }
            Destino::Nube { .. } => listos.push(Listo { destino: d, nombre, carpeta: None }),
        }
    }
    if listos.is_empty() {
        return if !errores.is_empty() {
            error(errores.join(". "))
        } else {
            e.resultado = Resultado::EsperaDisco;
            e.mensaje = format!("Conecte {}", texto::lista(&sin_disco));
            Ok(())
        };
    }

    // 2. Archivos de origen. Los destinos que estén dentro del origen no se copian.
    p.fase("Buscando archivos", 0, 0.0, 0.0);
    let origen = Path::new(tarea.origen.trim());
    let omitir: Vec<PathBuf> = listos.iter().filter_map(|l| l.carpeta.clone()).chain([t.temporal.clone()]).collect();
    let entradas = escanear(origen, &tarea.excluir, &omitir, &mut e.avisos)?;
    let archivos = entradas.iter().filter(|x| !x.carpeta).count();
    if archivos == 0 {
        // Una copia vacía haría que la limpieza fuera borrando las buenas.
        return error(format!("La carpeta {} no tiene archivos para copiar", tarea.origen));
    }
    let originales: u64 = entradas.iter().map(|x| x.tamano).sum();

    // 3. Comprimir
    std::fs::create_dir_all(&t.temporal).con(|| format!("No se puede usar la carpeta temporal {}", t.temporal.display()))?;
    let nombre = format!("{}_{}.{}", texto::nombre_archivo(&tarea.nombre), t.ahora.format("%Y-%m-%d_%H-%M-%S"), tarea.formato.extension());
    let archivo = t.temporal.join(&nombre);
    let previo: Option<Manifiesto> = std::fs::read(&t.manifiesto).ok().and_then(|b| serde_json::from_slice(&b).ok())
        .filter(|m: &Manifiesto| tarea.modo == Modo::Cambios && m.formato == tarea.formato && m.version_clave == tarea.version_clave);
    let base = base(&t.temporal, tarea);
    let previa = previo.as_ref().and_then(|m| {
        // Sirve la de cualquier destino accesible, aunque esta vez no se copie en él.
        tarea.destinos.iter().filter_map(|d| match d {
            Destino::Ruta { ruta, volumen, .. } => match destino::ubicar(ruta, volumen.as_ref()) {
                Lugar::Listo(c) => Some(c.join(&m.archivo)),
                Lugar::FaltaDisco(_) => None,
            },
            _ => None,
        }).chain([base.clone()])
            .find(|r| std::fs::metadata(r).is_ok_and(|x| x.len() == m.tamano))
    });
    let limpiar = Limpiar(archivo.clone());
    let (m, cuenta) = comprimir(t, &entradas, &archivo, previo.as_ref().zip(previa.as_deref()), originales, p, e)?;
    e.archivo = nombre.clone();
    e.originales = originales;
    e.tamano = m.tamano;
    e.nuevos = cuenta.nuevos;
    e.reutilizados = cuenta.reutilizados;

    // 4. Llevar la copia a cada destino. Si uno falla, los demás siguen.
    p.fase("Calculando huellas", m.tamano, 50.0, 53.0);
    let h = destino::huellas(&archivo, p)?;
    let tramo = 47.0 / listos.len() as f32;
    let mut guardadas = 0;
    let mut en_carpeta = false;
    for (i, l) in listos.iter().enumerate() {
        let (a, b) = (53.0 + tramo * i as f32, 53.0 + tramo * (i + 1) as f32);
        let reloj = Instant::now();
        match llevar(t, l, &archivo, &nombre, &h, p, (a, b)) {
            Ok((copia, lugar)) => {
                paso(e, &l.nombre, if l.carpeta.is_some() { "Copiada y verificada" } else { "Subida y verificada" }, reloj, true);
                if e.lugar.is_empty() || (l.carpeta.is_some() && !en_carpeta) {
                    e.lugar = lugar;
                }
                en_carpeta |= l.carpeta.is_some();
                estado.copias.push(copia);
                if matches!(l.destino, Destino::Ruta { volumen: Some(v), .. } if v.externo) {
                    e.retirar.push(l.nombre.clone());
                }
                guardadas += 1;
                limpiar_viejas(t, l, estado, p, e);
            }
            Err(Fallo::Detenido) => return Err(Fallo::Detenido),
            Err(x) => {
                log::error!("{}: {}: {x}", tarea.nombre, l.nombre);
                paso(e, &l.nombre, x.to_string(), reloj, false);
                // Muchos errores ya nombran la carpeta: no se repite.
                let x = x.to_string();
                errores.push(if x.contains(&l.nombre) { texto::mayuscula(&x) } else { format!("{}: {x}", l.nombre) });
                fallaron.push(l.destino.id().into());
            }
        }
    }

    // 5. Dejar lista la próxima copia rápida.
    if guardadas > 0 {
        let _ = std::fs::remove_file(&base);
        if !en_carpeta && tarea.modo == Modo::Cambios {
            // Solo hay nube: se conserva la última copia aquí para no tener que bajarla.
            std::fs::rename(&archivo, &base)?;
        }
        plataforma::escribir_entero(&t.manifiesto, &serde_json::to_vec(&m)?)?;
    }
    drop(limpiar);

    e.resultado = if !errores.is_empty() {
        Resultado::Error
    } else if !sin_disco.is_empty() {
        Resultado::EsperaDisco
    } else if !e.avisos.is_empty() {
        Resultado::ConAvisos
    } else {
        Resultado::Correcta
    };
    e.mensaje = match e.resultado {
        Resultado::Error => errores.join(". "),
        Resultado::EsperaDisco => format!("Conecte {}", texto::lista(&sin_disco)),
        Resultado::ConAvisos if e.avisos.len() == 1 => e.avisos[0].clone(),
        Resultado::ConAvisos => format!("{} archivos con avisos", e.avisos.len()),
        _ => String::new(),
    };
    Ok(())
}

pub fn base(temporal: &Path, t: &Tarea) -> PathBuf {
    temporal.join(format!("base_{}.{}", t.id, t.formato.extension()))
}

/// Borra el archivo temporal pase lo que pase.
struct Limpiar(PathBuf);

impl Drop for Limpiar {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn comprimir(
    t: &Trabajo, entradas: &[Entrada], archivo: &Path, previa: Option<(&Manifiesto, &Path)>, originales: u64, p: &Progreso, e: &mut Ejecucion,
) -> R<(Manifiesto, Cuenta)> {
    let mut previa = previa;
    loop {
        let avisos_antes = e.avisos.len();
        let r = intentar(t, entradas, archivo, previa, originales, p, e);
        match r {
            Ok(x) => return Ok(x),
            Err(Fallo::Detenido) => return Err(Fallo::Detenido),
            // La copia anterior puede estar dañada: se empieza de cero, sin usarla.
            Err(x) if previa.is_some() => {
                log::warn!("{}: {x}. Se vuelve a comprimir todo sin usar la copia anterior.", t.tarea.nombre);
                e.avisos.truncate(avisos_antes);
                e.pasos.clear();
                previa = None;
            }
            Err(x) => return Err(x),
        }
    }
}

fn intentar(
    t: &Trabajo, entradas: &[Entrada], archivo: &Path, previa: Option<(&Manifiesto, &Path)>, originales: u64, p: &Progreso, e: &mut Ejecucion,
) -> R<(Manifiesto, Cuenta)> {
    let tarea = t.tarea;
    let clave = tarea.clave.as_str();
    let archivos = entradas.iter().filter(|x| !x.carpeta).count();
    let origen = Path::new(tarea.origen.trim());
    let _ = std::fs::remove_file(archivo);
    let reloj = Instant::now();
    p.fase("Comprimiendo", originales, 0.0, 40.0);
    let (mut m, cuenta) = if tarea.formato == Formato::Zip {
        let mut foto = None;
        let mut instantanea = || -> R<PathBuf> {
            let i = plataforma::instantanea(origen)?;
            let r = i.ruta.clone();
            foto = Some(i);
            Ok(r)
        };
        comprimir::crear_zip(entradas, archivo, previa.map(|(manifiesto, ruta)| Anterior { ruta, manifiesto }), clave,
                             &mut instantanea, p, &mut e.avisos)?
    } else {
        externo::crear(tarea.formato, origen, entradas, archivo, previa.map(|x| x.1), clave, p, &mut e.avisos)?;
        let m = Manifiesto { formato: tarea.formato, tamano: std::fs::metadata(archivo)?.len(), ..Default::default() };
        (m, Cuenta { nuevos: archivos, reutilizados: 0, bytes_originales: originales })
    };
    m.archivo = archivo.file_name().unwrap_or_default().to_string_lossy().into_owned();
    m.version_clave = tarea.version_clave;
    let detalle = if cuenta.reutilizados > 0 {
        format!("{} archivos: {} nuevos o modificados, {} de la copia anterior", archivos, cuenta.nuevos, cuenta.reutilizados)
    } else {
        format!("{archivos} archivos")
    };
    paso(e, "Comprimida", detalle, reloj, true);

    let reloj = Instant::now();
    if tarea.formato == Formato::Zip {
        p.fase("Comprobando", cuenta.bytes_originales, 40.0, 50.0);
        comprimir::verificar_zip(archivo, &m, clave, p).con(|| "La comprobación de la copia falló".into())?;
        paso(e, "Comprobada", "Igual al original (SHA-256)", reloj, true);
    } else {
        p.fase("Comprobando", originales, 40.0, 50.0);
        externo::verificar(tarea.formato, archivo, clave, p)?;
        paso(e, "Comprobada", format!("Sin errores, según {}", if tarea.formato == Formato::Rar { "WinRAR" } else { "7-Zip" }), reloj, true);
    }
    Ok((m, cuenta))
}

fn llevar(t: &Trabajo, l: &Listo, archivo: &Path, nombre: &str, h: &Huellas, p: &Progreso, (a, b): (f32, f32)) -> R<(Copia, String)> {
    let mut copia = Copia {
        destino: l.destino.id().into(), carpeta: String::new(), nombre: nombre.into(), fecha: t.ahora, tamano: h.tamano, id: String::new(),
    };
    match (l.destino, &l.carpeta) {
        (Destino::Ruta { ruta, .. }, Some(carpeta)) => {
            // Se escribe y se vuelve a leer: el doble de bytes.
            p.fase(&format!("Copiando a {}", l.nombre), h.tamano * 2, a, b);
            destino::copiar(archivo, h, carpeta, nombre, p)?;
            copia.carpeta = ruta.clone();
            Ok((copia, carpeta.join(nombre).to_string_lossy().into_owned()))
        }
        (Destino::Nube { cuenta, carpeta, .. }, _) => {
            let Some(c) = t.config.cuenta(cuenta) else { return error("la cuenta ya no está vinculada; vincúlela en Ajustes") };
            p.fase(&format!("Subiendo a {}", l.nombre), h.tamano, a, b);
            let n = nube::conectar(c)?;
            copia.id = n.subir(&Subida { ruta: archivo, huellas: h, carpeta, nombre, progreso: p, limite: &t.limite })?;
            copia.carpeta = carpeta.clone();
            let web = match c.servicio {
                crate::modelo::Servicio::Dropbox => format!("https://www.dropbox.com/home/{}",
                    carpeta.split('/').filter(|x| !x.is_empty()).map(nube::codificar).collect::<Vec<_>>().join("/")),
                crate::modelo::Servicio::GoogleDrive => format!("https://drive.google.com/file/d/{}/view", copia.id),
            };
            Ok((copia, web))
        }
        _ => unreachable!(),
    }
}

/// Borra las copias que sobran en un destino que acaba de recibir una nueva y verificada.
fn limpiar_viejas(t: &Trabajo, l: &Listo, estado: &mut EstadoTarea, p: &Progreso, e: &mut Ejecucion) {
    let configurada = match l.destino {
        Destino::Ruta { ruta, .. } => ruta,
        Destino::Nube { carpeta, .. } => carpeta,
    };
    let propia = |c: &Copia| c.destino == l.destino.id() && &c.carpeta == configurada;
    // Lo que alguien borró a mano no cuenta para «las últimas 7».
    if let Some(carpeta) = &l.carpeta {
        estado.copias.retain(|c| !propia(c) || carpeta.join(&c.nombre).is_file());
    }
    let indices: Vec<usize> = (0..estado.copias.len()).filter(|&i| propia(&estado.copias[i])).collect();
    let fechas: Vec<_> = indices.iter().map(|&i| estado.copias[i].fecha).collect();
    let sobran: Vec<Copia> = retencion::sobrantes(&fechas, &t.tarea.guardar).into_iter().map(|i| estado.copias[indices[i]].clone()).collect();
    if sobran.is_empty() {
        return;
    }
    let reloj = Instant::now();
    let mut borradas = 0;
    for c in &sobran {
        let r = match (&l.carpeta, l.destino) {
            (Some(carpeta), _) => std::fs::remove_file(carpeta.join(&c.nombre)).map_err(Fallo::from),
            (None, Destino::Nube { cuenta, .. }) => t.config.cuenta(cuenta).ok_or(Fallo::Definitivo("cuenta no vinculada".into()))
                .and_then(nube::conectar).and_then(|n| n.borrar(&c.id, p)),
            _ => Ok(()),
        };
        match r {
            Ok(()) => {
                estado.copias.retain(|x| x != c);
                borradas += 1;
            }
            Err(x) => e.avisos.push(format!("No se pudo borrar la copia vieja {} de {}: {x}", c.nombre, l.nombre)),
        }
    }
    if borradas > 0 {
        paso(e, format!("Limpieza en {}", l.nombre), if borradas == 1 { "1 copia vieja borrada".into() } else { format!("{borradas} copias viejas borradas") }, reloj, true);
    }
}
