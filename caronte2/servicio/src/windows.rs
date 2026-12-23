//! Alta, baja y vida del servicio en Windows.

use nucleo::error::{error, Contexto, Fallo, R};
use nucleo::plataforma;
use std::ffi::OsString;
use std::path::Path;
use std::process::Command;
use std::sync::mpsc;
use std::time::Duration;
use windows_service::service::*;
use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
use windows_service::{define_windows_service, service_dispatcher};

const NOMBRE: &str = "CaronteSync2";

define_windows_service!(entrada, principal);

fn de(e: windows_service::Error) -> Fallo {
    match e {
        windows_service::Error::Winapi(x) => Fallo::Definitivo(x.to_string()),
        otro => Fallo::Definitivo(otro.to_string()),
    }
}

pub fn correr() -> R<()> {
    service_dispatcher::start(NOMBRE, entrada).map_err(de).con(|| "Esta orden la usa Windows. Para probar, use «consola»".into())
}

fn principal(_: Vec<OsString>) {
    let (tx, rx) = mpsc::channel();
    let Ok(control) = service_control_handler::register(NOMBRE, move |c| match c {
        ServiceControl::Stop | ServiceControl::Shutdown => {
            let _ = tx.send(());
            ServiceControlHandlerResult::NoError
        }
        ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
        _ => ServiceControlHandlerResult::NotImplemented,
    }) else { return };
    let estado = |s: ServiceState, codigo: u32, espera: u64| {
        let _ = control.set_service_status(ServiceStatus {
            service_type: ServiceType::OWN_PROCESS,
            current_state: s,
            controls_accepted: if s == ServiceState::Running { ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN } else { ServiceControlAccept::empty() },
            exit_code: ServiceExitCode::Win32(codigo),
            checkpoint: 0,
            wait_hint: Duration::from_secs(espera),
            process_id: None,
        });
    };
    estado(ServiceState::StartPending, 0, 30);
    match crate::arrancar(false) {
        Ok(central) => {
            estado(ServiceState::Running, 0, 0);
            let _ = rx.recv();
            estado(ServiceState::StopPending, 0, 15);
            central.apagar();
            log::info!("Servicio detenido");
            estado(ServiceState::Stopped, 0, 0);
        }
        // Un código distinto de cero hace que Windows lo reintente.
        Err(_) => estado(ServiceState::Stopped, 1, 0),
    }
}

/// Solo el sistema y los administradores: aquí están las claves y lo que el servicio va a leer y escribir.
fn proteger_carpeta(datos: &Path) -> R<()> {
    std::fs::create_dir_all(datos).con(|| format!("No se puede crear {}", datos.display()))?;
    let icacls = |ruta: &Path, args: &[&str]| Command::new("icacls").arg(ruta).args(args).output().is_ok_and(|s| s.status.success());
    // Los permisos con (OI)(CI) van solo en la carpeta. Aplicados también a los archivos, que era lo
    // que hacía la 2.0.2, Windows los deja sin permisos y ni el servicio puede leerlos.
    if !icacls(datos, &["/inheritance:r", "/grant:r", "*S-1-5-18:(OI)(CI)F", "*S-1-5-32-544:(OI)(CI)F", "/C", "/Q"]) {
        eprintln!("Aviso: no se pudieron limitar los permisos de {}", datos.display());
    }
    // Lo de adentro los hereda de la carpeta. Esto además repara lo que dejó bloqueado la 2.0.2.
    if std::fs::read_dir(datos).is_ok_and(|mut d| d.next().is_some()) {
        icacls(&datos.join("*"), &["/reset", "/T", "/C", "/Q"]);
    }
    for n in ["config.json", "estado.json", "registro.log"] {
        if let Err(e) = std::fs::OpenOptions::new().read(true).write(true).open(datos.join(n)) {
            if e.kind() == std::io::ErrorKind::PermissionDenied {
                return error(format!("Windows no deja abrir {}: {e}", datos.join(n).display()));
            }
        }
    }
    Ok(())
}

pub fn instalar_avisando() -> R<()> {
    let r = instalar();
    if let Err(e) = &r {
        avisar(&format!("No se pudo iniciar el servicio de CaronteSync.\n\n{e}"));
    }
    r
}

fn avisar(texto: &str) {
    #[link(name = "user32")]
    extern "system" {
        fn MessageBoxW(h: isize, texto: *const u16, titulo: *const u16, tipo: u32) -> i32;
    }
    let w = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    // 0x10010 = icono de error, delante de las demás ventanas
    unsafe { MessageBoxW(0, w(texto).as_ptr(), w("CaronteSync").as_ptr(), 0x10010) };
}

/// Lo último que el servicio dejó escrito como error, para explicar por qué no arrancó.
fn ultimo_error(datos: &Path) -> String {
    let t = std::fs::read(datos.join("registro.log")).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    t.lines().rev().take(20).find_map(|l| l.split_once(" ERROR ").map(|x| x.1.trim().to_string()))
        .unwrap_or_else(|| format!("El servicio se cerró sin dejar explicación. Registro: {}", datos.join("registro.log").display()))
}

/// Detiene el servicio y espera a que termine de verdad.
fn parar(s: &Service) -> R<()> {
    for i in 0..80 {
        if s.query_status().map_err(de)?.current_state == ServiceState::Stopped {
            return Ok(());
        }
        if i % 10 == 0 {
            let _ = s.stop();
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    error("El servicio no se detuvo")
}

pub fn detener() -> R<()> {
    let m = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT).map_err(de)?;
    match m.open_service(NOMBRE, ServiceAccess::QUERY_STATUS | ServiceAccess::STOP) {
        Ok(s) => parar(&s),
        Err(_) => Ok(()),
    }
}

pub fn instalar() -> R<()> {
    let datos = plataforma::carpeta_datos();
    proteger_carpeta(&datos)?;
    let m = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE)
        .map_err(de).con(|| "Hace falta ser administrador".into())?;
    let info = ServiceInfo {
        name: NOMBRE.into(),
        display_name: "CaronteSync".into(),
        service_type: ServiceType::OWN_PROCESS,
        start_type: ServiceStartType::AutoStart,
        error_control: ServiceErrorControl::Normal,
        executable_path: std::env::current_exe()?,
        launch_arguments: vec!["servicio".into()],
        dependencies: vec![],
        account_name: None,
        account_password: None,
    };
    let acceso = ServiceAccess::CHANGE_CONFIG | ServiceAccess::START | ServiceAccess::STOP | ServiceAccess::QUERY_STATUS;
    let s = match m.open_service(NOMBRE, acceso) {
        Ok(s) => {
            s.change_config(&info).map_err(de)?;
            s
        }
        Err(_) => crear(&m, &info, acceso)?,
    };
    let _ = s.set_description("Hace las copias de seguridad programadas en CaronteSync.");
    let _ = s.update_failure_actions(ServiceFailureActions {
        reset_period: ServiceFailureResetPeriod::After(Duration::from_secs(86400)),
        reboot_msg: None,
        command: None,
        actions: Some([10, 60, 300].map(|n| ServiceAction { action_type: ServiceActionType::Restart, delay: Duration::from_secs(n) }).to_vec()),
    });
    let _ = s.set_failure_actions_on_non_crash_failures(true);
    // Se arranca de nuevo aunque esté en marcha: puede ser el ejecutable anterior.
    parar(&s)?;
    s.start::<&str>(&[]).map_err(de).con(|| "No se pudo arrancar el servicio".into())?;
    // No basta con que Windows acepte la orden: hay que ver que siga en pie.
    let mut seguidas = 0;
    for _ in 0..80 {
        std::thread::sleep(Duration::from_millis(500));
        match s.query_status().map_err(de)?.current_state {
            ServiceState::Running => seguidas += 1,
            ServiceState::Stopped => return error(ultimo_error(&datos)),
            _ => seguidas = 0,
        }
        if seguidas >= 4 {
            println!("Servicio instalado y en marcha.");
            return Ok(());
        }
    }
    error("El servicio no terminó de arrancar")
}

/// Tras desinstalar, Windows puede tardar en soltar el servicio anterior (error 1072), sobre todo si
/// está abierta la ventana Servicios o el Administrador de tareas.
fn crear(m: &ServiceManager, info: &ServiceInfo, acceso: ServiceAccess) -> R<Service> {
    for i in 0.. {
        match m.create_service(info, acceso) {
            Ok(s) => return Ok(s),
            Err(windows_service::Error::Winapi(e)) if e.raw_os_error() == Some(1072) => {
                if i == 40 {
                    return error("Windows todavía no soltó el servicio anterior. Cierre las ventanas Servicios y Administrador de tareas y vuelva a intentarlo; si sigue igual, reinicie el equipo.");
                }
                std::thread::sleep(Duration::from_millis(500));
            }
            Err(e) => return Err(de(e)).con(|| "No se pudo crear el servicio".into()),
        }
    }
    unreachable!()
}

pub fn desinstalar() -> R<()> {
    let m = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT).map_err(de)?;
    let Ok(s) = m.open_service(NOMBRE, ServiceAccess::QUERY_STATUS | ServiceAccess::STOP | ServiceAccess::DELETE) else { return Ok(()) };
    let _ = parar(&s);
    s.delete().map_err(de).con(|| "No se pudo quitar el servicio".into())?;
    println!("Servicio quitado.");
    Ok(())
}
