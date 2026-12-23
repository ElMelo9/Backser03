use super::{Espacio, Instantanea};
use crate::comprimir::hex;
use crate::error::{error, Contexto, Fallo, R};
use crate::modelo::Volumen;
use crate::progreso::Progreso;
use base64::prelude::*;
use sha2::{Digest, Sha256};
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::FromRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use windows::core::{HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::NetworkManagement::WNet::*;
use windows::Win32::Security::Authorization::*;
use windows::Win32::Security::Cryptography::*;
use windows::Win32::Security::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Ioctl::*;
use windows::Win32::System::Pipes::*;
use windows::Win32::System::IO::DeviceIoControl;

const TUBERIA: &str = r"\\.\pipe\CaronteSync2";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Que un lector de tarjetas vacío no abra un mensaje de Windows ni frene el servicio.
pub fn preparar_proceso() {
    use windows::Win32::System::Diagnostics::Debug::{SetErrorMode, SEM_FAILCRITICALERRORS, SEM_NOOPENFILEERRORBOX};
    use windows::Win32::System::Threading::{GetCurrentProcess, SetPriorityClass, BELOW_NORMAL_PRIORITY_CLASS};
    unsafe {
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOOPENFILEERRORBOX);
        // Las copias ceden el procesador a los demás programas del servidor.
        let _ = SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS);
    };
}

pub fn sin_ventana(c: &mut Command) {
    c.creation_flags(CREATE_NO_WINDOW);
}

/// "H:" si la ruta empieza por una letra de unidad.
fn letra(ruta: &str) -> Option<String> {
    let b = ruta.as_bytes();
    (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':').then(|| ruta[..2].to_uppercase())
}

pub fn volumen(ruta: &str) -> Option<Volumen> {
    let unidad = letra(ruta)?;
    let raiz = HSTRING::from(format!("{unidad}\\"));
    let mut nombre = [0u16; 261];
    let mut serie = 0u32;
    unsafe { GetVolumeInformationW(&raiz, Some(&mut nombre), Some(&mut serie), None, None, None) }.ok()?;
    let fin = nombre.iter().position(|&c| c == 0).unwrap_or(0);
    Some(Volumen { serie, etiqueta: String::from_utf16_lossy(&nombre[..fin]), externo: externo(&unidad) })
}

/// Disco extraíble, o fijo pero conectado por USB.
fn externo(unidad: &str) -> bool {
    match unsafe { GetDriveTypeW(&HSTRING::from(format!("{unidad}\\"))) } {
        2 => true,
        3 => bus_usb(unidad).unwrap_or(false),
        _ => false,
    }
}

fn bus_usb(unidad: &str) -> Option<bool> {
    unsafe {
        let d = CreateFileW(&HSTRING::from(format!(r"\\.\{unidad}")), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, None,
                            OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None).ok()?;
        let consulta = STORAGE_PROPERTY_QUERY {
            PropertyId: StorageDeviceProperty, QueryType: PropertyStandardQuery, ..Default::default()
        };
        let mut salida = [0u64; 128];     // u64: alineada para la estructura
        let r = DeviceIoControl(d, IOCTL_STORAGE_QUERY_PROPERTY, Some(&consulta as *const _ as _),
                                size_of::<STORAGE_PROPERTY_QUERY>() as u32, Some(salida.as_mut_ptr() as _),
                                size_of_val(&salida) as u32, None, None);
        let _ = CloseHandle(d);
        r.ok()?;
        Some((*(salida.as_ptr() as *const STORAGE_DEVICE_DESCRIPTOR)).BusType == BusTypeUsb)
    }
}

pub fn raiz_de_serie(serie: u32) -> Option<String> {
    let mascara = unsafe { GetLogicalDrives() };
    (0..26u8).filter(|i| mascara & (1 << i) != 0)
        .map(|i| format!("{}:", (b'A' + i) as char))
        // Las unidades de disquete y CD vacías tardan; las de red no son discos externos.
        .filter(|u| matches!(unsafe { GetDriveTypeW(&HSTRING::from(format!("{u}\\"))) }, 2 | 3) && !matches!(u.as_str(), "A:" | "B:"))
        .find(|u| volumen(u).is_some_and(|v| v.serie == serie))
        .map(|u| format!("{u}\\"))
}

pub fn espacio(ruta: &Path) -> Option<Espacio> {
    // La carpeta puede no existir todavía: se pregunta por la primera que exista.
    let existente = ruta.ancestors().find(|p| p.exists())?;
    let (mut libre, mut total) = (0u64, 0u64);
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(existente.as_os_str()), Some(&mut libre), Some(&mut total), None) }.ok()?;
    Some(Espacio { libre, total })
}

/// Relee sin la memoria intermedia de Windows, para comprobar lo que quedó en el disco.
pub fn huella_desde_disco(ruta: &Path, progreso: &Progreso) -> R<String> {
    const TAM: usize = 1 << 20;
    let Ok(mut f) = OpenOptions::new().read(true).custom_flags(FILE_FLAG_NO_BUFFERING.0).open(ruta) else {
        return crate::destino::huella_simple(ruta, progreso);
    };
    // La lectura sin memoria intermedia exige direcciones y tamaños múltiplos del sector.
    let mut memoria = vec![0u8; TAM + 4096];
    let corrimiento = memoria.as_ptr().align_offset(4096);
    let bloque = &mut memoria[corrimiento..corrimiento + TAM];
    let mut suma = Sha256::new();
    let mut primero = true;
    loop {
        progreso.comprobar()?;
        let n = match f.read(bloque) {
            Ok(n) => n,
            // Algunas carpetas de red no la admiten.
            Err(_) if primero => return crate::destino::huella_simple(ruta, progreso),
            Err(e) => return Err(e.into()),
        };
        primero = false;
        if n == 0 {
            return Ok(hex(&suma.finalize()));
        }
        suma.update(&bloque[..n]);
        progreso.sumar(n as u64);
        if n % 512 != 0 {
            return Ok(hex(&suma.finalize()));     // última parte: ya no se puede seguir leyendo alineado
        }
    }
}

// --- Secretos: cifrados con la clave de este equipo (DPAPI) ---

fn blob(d: &[u8]) -> CRYPT_INTEGER_BLOB {
    CRYPT_INTEGER_BLOB { cbData: d.len() as u32, pbData: d.as_ptr() as *mut u8 }
}

unsafe fn tomar(b: CRYPT_INTEGER_BLOB) -> Vec<u8> {
    let v = std::slice::from_raw_parts(b.pbData, b.cbData as usize).to_vec();
    let _ = LocalFree(Some(HLOCAL(b.pbData as _)));
    v
}

pub fn proteger(texto: &str) -> R<String> {
    let mut s = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptProtectData(&blob(texto.as_bytes()), PCWSTR::null(), None, None, None,
                         CRYPTPROTECT_LOCAL_MACHINE | CRYPTPROTECT_UI_FORBIDDEN, &mut s).map_err(de_windows)?;
        Ok(BASE64_STANDARD.encode(tomar(s)))
    }
}

pub fn desproteger(sellado: &str) -> R<String> {
    let datos = BASE64_STANDARD.decode(sellado).map_err(|_| Fallo::Definitivo("secreto dañado".into()))?;
    let mut s = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptUnprotectData(&blob(&datos), None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut s)
            .map_err(|_| Fallo::Definitivo("la clave guardada es de otro equipo; escríbala de nuevo".into()))?;
        String::from_utf8(tomar(s)).map_err(|_| Fallo::Definitivo("secreto dañado".into()))
    }
}

fn de_windows(e: windows::core::Error) -> Fallo {
    Fallo::Definitivo(e.message().trim().to_string())
}

// --- Carpetas de red ---

pub struct ConexionRed(Option<HSTRING>);

impl Drop for ConexionRed {
    fn drop(&mut self) {
        if let Some(n) = &self.0 {
            unsafe { let _ = WNetCancelConnection2W(n, NET_CONNECT_FLAGS(0), false); }
        }
    }
}

/// `\\servidor\recurso` de una ruta de red.
fn recurso(ruta: &str) -> Option<String> {
    let mut p = ruta.strip_prefix(r"\\")?.split('\\');
    Some(format!(r"\\{}\{}", p.next().filter(|s| !s.is_empty() && *s != "?" && *s != ".")?, p.next().filter(|s| !s.is_empty())?))
}

/// Abre la sesión en la carpeta de red mientras viva el resultado.
pub fn conectar_red(ruta: &str, usuario: &str, clave: &str) -> R<ConexionRed> {
    let Some(r) = recurso(ruta).filter(|_| !usuario.is_empty()) else { return Ok(ConexionRed(None)) };
    let nombre = HSTRING::from(&r);
    let mut ancho: Vec<u16> = nombre.to_vec();
    ancho.push(0);
    let n = NETRESOURCEW { dwType: RESOURCETYPE_DISK, lpRemoteName: PWSTR(ancho.as_mut_ptr()), ..Default::default() };
    let conectar = || unsafe {
        WNetAddConnection2W(&n, &HSTRING::from(clave), &HSTRING::from(usuario), NET_CONNECT_FLAGS(CONNECT_TEMPORARY.0))
    };
    let mut e = conectar();
    if e == ERROR_SESSION_CREDENTIAL_CONFLICT {
        unsafe { let _ = WNetCancelConnection2W(&nombre, NET_CONNECT_FLAGS(0), true); }
        e = conectar();
    }
    if e == NO_ERROR || e == ERROR_ALREADY_ASSIGNED {
        return Ok(ConexionRed(Some(nombre)));
    }
    error(format!("No se pudo entrar a {r} con el usuario {usuario}: {}", de_windows(e.to_hresult().into())))
}

/// Una unidad de red (Z:) solo existe en la sesión del usuario: se cambia por su ruta completa.
pub fn ruta_real(ruta: &str) -> String {
    let Some(unidad) = letra(ruta) else { return ruta.into() };
    let mut b = [0u16; 1024];
    let mut n = b.len() as u32;
    let e = unsafe { WNetGetConnectionW(&HSTRING::from(&unidad), Some(PWSTR(b.as_mut_ptr())), &mut n) };
    if e != NO_ERROR {
        return ruta.into();
    }
    let fin = b.iter().position(|&c| c == 0).unwrap_or(0);
    format!("{}{}", String::from_utf16_lossy(&b[..fin]), &ruta[2..])
}

// --- Instantáneas (VSS) ---

fn powershell(guion: &str) -> R<String> {
    let mut c = Command::new("powershell.exe");
    c.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", guion]);
    sin_ventana(&mut c);
    let s = c.output().con(|| "No se pudo ejecutar PowerShell".into())?;
    if !s.status.success() {
        return error(String::from_utf8_lossy(&s.stderr).lines().next().unwrap_or("error de PowerShell").to_string());
    }
    Ok(String::from_utf8_lossy(&s.stdout).trim().to_string())
}

/// Foto del disco donde está `carpeta`. Hace falta ser administrador (el servicio lo es).
pub fn instantanea(carpeta: &Path) -> R<Instantanea> {
    let texto = carpeta.to_string_lossy();
    let Some(unidad) = letra(&texto) else { return error("solo se puede en discos de este equipo") };
    let r = powershell(&format!(
        "$ErrorActionPreference='Stop'; $r=(Get-WmiObject -List Win32_ShadowCopy).Create('{unidad}\\','ClientAccessible'); \
         if($r.ReturnValue -ne 0){{ throw ('Windows no pudo crear la instantanea, codigo '+$r.ReturnValue) }}; \
         $s=Get-WmiObject Win32_ShadowCopy | Where-Object {{ $_.ID -eq $r.ShadowID }}; Write-Output ($s.ID+'|'+$s.DeviceObject)"
    ))?;
    let Some((id, equipo)) = r.split_once('|') else { return error("respuesta inesperada de Windows") };
    let id = id.to_string();
    let resto = texto[2..].trim_start_matches(['\\', '/']).replace('/', "\\");
    Ok(Instantanea {
        ruta: PathBuf::from(format!("{equipo}\\{resto}")),
        al_soltar: Some(Box::new(move || {
            if let Err(e) = powershell(&format!(
                "Get-WmiObject Win32_ShadowCopy | Where-Object {{ $_.ID -eq '{id}' }} | ForEach-Object {{ $_.Delete() }}")) {
                log::warn!("No se pudo borrar la instantánea {id}: {e}");
            }
        })),
    })
}

// --- Comunicación con la ventana ---

/// Identificador de seguridad (SID) de una cuenta: "EQUIPO\usuario" -> "S-1-5-..."
pub fn permitir_usuario(cuenta: &str) -> R<String> {
    unsafe {
        let nombre = HSTRING::from(cuenta);
        let (mut a, mut b, mut uso) = (0u32, 0u32, SID_NAME_USE::default());
        let _ = LookupAccountNameW(PCWSTR::null(), &nombre, None, &mut a, None, &mut b, &mut uso);
        let mut sid = vec![0u8; a.max(1) as usize];
        let mut dominio = vec![0u16; b.max(1) as usize];
        let p = PSID(sid.as_mut_ptr() as _);
        LookupAccountNameW(PCWSTR::null(), &nombre, Some(p), &mut a, Some(PWSTR(dominio.as_mut_ptr())), &mut b, &mut uso)
            .map_err(de_windows).con(|| format!("No existe el usuario {cuenta}"))?;
        let mut texto = PWSTR::null();
        ConvertSidToStringSidW(p, &mut texto).map_err(de_windows)?;
        let s = texto.to_string().unwrap_or_default();
        let _ = LocalFree(Some(HLOCAL(texto.0 as _)));
        Ok(s)
    }
}

struct Manija(HANDLE);
unsafe impl Send for Manija {}

/// Atiende peticiones: una línea de JSON por conexión. Solo pueden conectarse el sistema,
/// los administradores y los usuarios indicados, y nunca desde otro equipo.
pub fn servir(permitidos: &[String], atender: impl Fn(&str) -> String + Send + Sync + 'static) -> R<()> {
    let mut sddl = String::from("D:P(A;;GA;;;SY)(A;;GA;;;BA)");
    for s in permitidos.iter().filter(|s| s.starts_with("S-1-") && s[1..].chars().all(|c| c == '-' || c.is_ascii_digit())) {
        sddl.push_str(&format!("(A;;0x12019b;;;{s})"));
    }
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(&HSTRING::from(sddl), SDDL_REVISION_1, &mut descriptor, None)
            .map_err(de_windows)?;
    }
    let descriptor = descriptor.0 as usize;     // vive lo que el proceso
    let crear = move |primera: bool| -> R<Manija> {
        let sa = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: descriptor as _, bInheritHandle: false.into(),
        };
        // La primera falla si otro programa ya creó una tubería con este nombre.
        let modo = if primera { PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE } else { PIPE_ACCESS_DUPLEX };
        let h = unsafe {
            CreateNamedPipeW(&HSTRING::from(TUBERIA), modo, PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                             PIPE_UNLIMITED_INSTANCES, 65536, 65536, 0, Some(&sa))
        };
        if h == INVALID_HANDLE_VALUE { Err(de_windows(windows::core::Error::from_thread())) } else { Ok(Manija(h)) }
    };
    let mut siguiente = crear(true).con(|| "Ya hay otro CaronteSync funcionando".into())?;
    let atender = Arc::new(atender);
    std::thread::spawn(move || loop {
        let conectado = unsafe { ConnectNamedPipe(siguiente.0, None) };
        let listo = conectado.is_ok() || unsafe { GetLastError() } == ERROR_PIPE_CONNECTED;
        let esta = std::mem::replace(&mut siguiente, loop {
            match crear(false) {
                Ok(h) => break h,
                Err(e) => {
                    log::error!("Tubería: {e}");
                    std::thread::sleep(std::time::Duration::from_secs(1));
                }
            }
        });
        if !listo {
            unsafe { let _ = CloseHandle(esta.0); }
            continue;
        }
        let atender = atender.clone();
        std::thread::spawn(move || {
            let esta = esta;
            let mut f = unsafe { File::from_raw_handle(esta.0 .0) };
            let mut linea = String::new();
            if BufReader::new(&f).read_line(&mut linea).is_ok() && !linea.is_empty() {
                let _ = f.write_all((atender(&linea) + "\n").as_bytes());
                unsafe {
                    let _ = FlushFileBuffers(esta.0);
                    let _ = DisconnectNamedPipe(esta.0);
                }
            }
        });
    });
    Ok(())
}

pub fn pedir(peticion: &str) -> std::io::Result<String> {
    let mut intentos = 0;
    let mut f = loop {
        // SECURITY_IDENTIFICATION: quien atienda no puede actuar en nombre del usuario.
        match OpenOptions::new().read(true).write(true).security_qos_flags(0x0001_0000).open(TUBERIA) {
            Ok(f) => break f,
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY.0 as i32) && intentos < 50 => {
                intentos += 1;
                std::thread::sleep(std::time::Duration::from_millis(40));
            }
            Err(e) => return Err(e),
        }
    };
    f.write_all(format!("{peticion}\n").as_bytes())?;
    let mut linea = String::new();
    BufReader::new(f).read_line(&mut linea)?;
    Ok(linea)
}
