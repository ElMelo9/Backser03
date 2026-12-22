//! 7z y RAR, con los programas que saben crearlos.
//!
//! 7-Zip va incluido (7za.exe). RAR es un formato cerrado: solo lo crea WinRAR, así que se
//! usa el que esté instalado. Ambos pueden actualizar una copia anterior: conservan lo que
//! no cambió y comprimen solo lo nuevo, igual que hacemos con ZIP.

use crate::error::{error, Contexto, Fallo, R};
use crate::escaneo::Entrada;
use crate::modelo::Formato;
use crate::progreso::Progreso;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

pub fn programa(formato: Formato) -> R<PathBuf> {
    match formato {
        Formato::Zip => error("ZIP no usa un programa externo"),
        Formato::SieteZ => {
            let propia = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join("7za.exe")));
            let sistema = ["/usr/bin/7za", "/usr/bin/7z"].map(PathBuf::from);
            propia.into_iter().chain(sistema).find(|p| p.is_file())
                .ok_or_else(|| Fallo::Definitivo("Falta 7za.exe junto a CaronteSync. Vuelva a instalarlo.".into()))
        }
        Formato::Rar => rar().ok_or_else(|| Fallo::Definitivo(
            "No se encuentra WinRAR. Instálelo en este equipo o elija otro formato.".into())),
    }
}

fn rar() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("CARONTE_RAR") {
        return Some(p.into());
    }
    ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"].iter()
        .filter_map(std::env::var_os)
        .map(|p| Path::new(&p).join("WinRAR").join("Rar.exe"))
        .find(|p| p.is_file())
}

pub fn hay_rar() -> bool {
    rar().is_some()
}

/// Crea `salida` desde `raiz`. Si hay `anterior`, conserva de ella lo que no cambió.
#[allow(clippy::too_many_arguments)]
pub fn crear(
    formato: Formato, raiz: &Path, entradas: &[Entrada], salida: &Path, anterior: Option<&Path>, clave: &str,
    progreso: &Progreso, avisos: &mut Vec<String>,
) -> R<()> {
    let exe = programa(formato)?;
    let lista = salida.with_extension("lista");
    escribir_lista(&lista, formato, entradas)?;
    let mut c = Command::new(&exe);
    c.current_dir(raiz);
    match formato {
        Formato::SieteZ => {
            if let Some(a) = anterior {
                // p0 q0: lo borrado del origen no pasa. x2 y2: modificado, se comprime. z1: igual, se conserva.
                c.arg("u").arg(a).arg("-u-").arg(con_ruta("-up0q0r2x2y2z1w2!", salida));
            } else {
                c.arg("a").arg(salida);
            }
            c.args(["-t7z", "-ms=off", "-mx=5", "-ssw", "-y", "-bb0", "-bsp1", "-scsUTF-8", "-sccUTF-8"]);
            if !clave.is_empty() {
                c.args(["-mhe=on", "-p"]);     // la clave se pasa por la entrada, no se ve en la lista de procesos
            }
            c.arg(con_ruta("@", &lista));
        }
        Formato::Rar => {
            if let Some(a) = anterior {
                std::fs::copy(a, salida).con(|| "No se pudo leer la copia anterior".into())?;
            }
            // u: agrega y actualiza. -as: quita lo que ya no está en la lista.
            c.args(["u", "-as", "-r-", "-m3", "-dh", "-y", "-o+", "-scul", "-scfr", "-idc"]);
            if !clave.is_empty() {
                c.arg("-hp");
            }
            c.arg("--").arg(salida).arg(con_ruta("@", &lista));
        }
        Formato::Zip => unreachable!(),
    }
    let r = ejecutar(c, clave, 2, progreso);
    let _ = std::fs::remove_file(&lista);
    let (codigo, texto) = r?;
    match codigo {
        0 => Ok(()),
        // 1 = terminó con advertencias (archivos que no se pudieron abrir)
        1 => {
            let lineas: Vec<_> = texto.lines().map(str::trim)
                .filter(|l| !l.is_empty() && !l.contains('%')).collect();
            avisos.push(format!("{}: {}", formato.nombre(), lineas[lineas.len().saturating_sub(4)..].join(" ")));
            Ok(())
        }
        c => error(format!("{} terminó con el error {c}: {}", formato.nombre(), final_de(&texto))),
    }
}

pub fn verificar(formato: Formato, archivo: &Path, clave: &str, progreso: &Progreso) -> R<()> {
    let mut c = Command::new(programa(formato)?);
    match formato {
        Formato::SieteZ => c.args(["t", "-y", "-bb0", "-bsp1", "-sccUTF-8"]).arg(archivo),
        _ => {
            c.args(["t", "-y", "-idc", "-scfr"]);
            if !clave.is_empty() {
                c.arg("-p");
            }
            c.arg("--").arg(archivo)
        }
    };
    let (codigo, texto) = ejecutar(c, clave, 1, progreso)?;
    if codigo == 0 { Ok(()) } else { error(format!("la comprobación falló: {}", final_de(&texto))) }
}

fn con_ruta(prefijo: &str, ruta: &Path) -> std::ffi::OsString {
    let mut s = std::ffi::OsString::from(prefijo);
    s.push(ruta);
    s
}

/// 7-Zip lee UTF-8; RAR, UTF-16. Las carpetas solo se nombran si están vacías.
fn escribir_lista(lista: &Path, formato: Formato, entradas: &[Entrada]) -> R<()> {
    let sep = std::path::MAIN_SEPARATOR_STR;
    let mut texto = String::new();
    for (i, e) in entradas.iter().enumerate() {
        let vacia = e.carpeta && !entradas.get(i + 1..).unwrap_or(&[]).iter()
            .take_while(|x| x.rel.starts_with(&e.rel)).any(|x| x.rel.starts_with(&format!("{}/", e.rel)));
        if !e.carpeta || vacia {
            texto.push_str(&e.rel.replace('/', sep));
            texto.push_str(if cfg!(windows) { "\r\n" } else { "\n" });
        }
    }
    let datos = if formato == Formato::Rar {
        let mut b = vec![0xFF, 0xFE];
        texto.encode_utf16().for_each(|u| b.extend(u.to_le_bytes()));
        b
    } else {
        texto.into_bytes()
    };
    std::fs::write(lista, datos).con(|| "No se pudo escribir la lista de archivos".into())
}

fn final_de(texto: &str) -> String {
    let lineas: Vec<_> = texto.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let t = lineas[lineas.len().saturating_sub(3)..].join(" ");
    t.chars().rev().take(300).collect::<Vec<_>>().into_iter().rev().collect()
}

/// Ejecuta sin ventana, escribe la clave por la entrada, sigue el porcentaje y atiende la detención.
fn ejecutar(mut c: Command, clave: &str, veces_clave: usize, progreso: &Progreso) -> R<(i32, String)> {
    crate::plataforma::sin_ventana(&mut c);
    if cfg!(not(windows)) {
        c.env("LC_ALL", "C.UTF-8");
    }
    let mut hijo = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()
        .con(|| "No se pudo iniciar el compresor".into())?;
    if let Some(mut entrada) = hijo.stdin.take() {
        for _ in 0..veces_clave {
            let _ = entrada.write_all(format!("{clave}\n").as_bytes());
        }
    }
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    let mut hilos = vec![];
    for tubo in [hijo.stdout.take().map(|t| Box::new(t) as Box<dyn Read + Send>),
                 hijo.stderr.take().map(|t| Box::new(t) as Box<dyn Read + Send>)].into_iter().flatten() {
        let tx = tx.clone();
        hilos.push(std::thread::spawn(move || {
            let mut tubo = tubo;
            let mut b = [0u8; 4096];
            while let Ok(n) = tubo.read(&mut b) {
                if n == 0 || tx.send(b[..n].to_vec()).is_err() {
                    break;
                }
            }
        }));
    }
    drop(tx);
    let total = progreso.ver().total;
    let mut texto: Vec<u8> = vec![];
    loop {
        if let Err(e) = progreso.comprobar() {
            let _ = hijo.kill();
            let _ = hijo.wait();
            return Err(e);
        }
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(b) => {
                if let Some(p) = porcentaje(&b) {
                    progreso.poner(total / 100 * p);
                }
                texto.extend(b);
                if texto.len() > 1 << 20 {
                    texto.drain(..1 << 19);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    hilos.into_iter().for_each(|h| drop(h.join()));
    let codigo = hijo.wait()?.code().unwrap_or(-1);
    // Los compresores borran el porcentaje con retrocesos.
    let texto = String::from_utf8_lossy(&texto).replace('\u{8}', "\n").replace('\r', "\n");
    Ok((codigo, texto))
}

/// Último "NN%" de un trozo de salida.
fn porcentaje(b: &[u8]) -> Option<u64> {
    let fin = b.iter().rposition(|&c| c == b'%')?;
    let ini = b[..fin].iter().rposition(|c| !c.is_ascii_digit()).map_or(0, |i| i + 1);
    std::str::from_utf8(&b[ini..fin]).ok()?.parse().ok().filter(|p| *p <= 100)
}
