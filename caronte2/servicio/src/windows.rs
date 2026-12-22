//! Alta, baja y vida del servicio en Windows.

use nucleo::error::{Contexto, Fallo, R};
use nucleo::plataforma;
use std::ffi::OsString;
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

pub fn instalar() -> R<()> {
    let datos = plataforma::carpeta_datos();
    std::fs::create_dir_all(&datos).con(|| format!("No se puede crear {}", datos.display()))?;
    // Aquí están las claves y lo que el servicio va a leer y escribir: solo el sistema y los administradores.
    let r = Command::new("icacls").arg(&datos).args(["/inheritance:r", "/grant:r", "*S-1-5-18:(OI)(CI)F", "*S-1-5-32-544:(OI)(CI)F", "/T", "/C", "/Q"]).output();
    if !r.is_ok_and(|s| s.status.success()) {
        eprintln!("Aviso: no se pudieron limitar los permisos de {}", datos.display());
    }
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
        Err(_) => m.create_service(&info, acceso).map_err(de).con(|| "No se pudo crear el servicio".into())?,
    };
    let _ = s.set_description("Hace las copias de seguridad programadas en CaronteSync.");
    let _ = s.update_failure_actions(ServiceFailureActions {
        reset_period: ServiceFailureResetPeriod::After(Duration::from_secs(86400)),
        reboot_msg: None,
        command: None,
        actions: Some([10, 60, 300].map(|n| ServiceAction { action_type: ServiceActionType::Restart, delay: Duration::from_secs(n) }).to_vec()),
    });
    let _ = s.set_failure_actions_on_non_crash_failures(true);
    if s.query_status().map_err(de)?.current_state == ServiceState::Stopped {
        s.start::<&str>(&[]).map_err(de).con(|| "No se pudo arrancar el servicio".into())?;
    }
    println!("Servicio instalado y en marcha.");
    Ok(())
}

pub fn desinstalar() -> R<()> {
    let m = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT).map_err(de)?;
    let Ok(s) = m.open_service(NOMBRE, ServiceAccess::QUERY_STATUS | ServiceAccess::STOP | ServiceAccess::DELETE) else { return Ok(()) };
    let _ = s.stop();
    for _ in 0..60 {
        if s.query_status().is_ok_and(|x| x.current_state == ServiceState::Stopped) {
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    s.delete().map_err(de).con(|| "No se pudo quitar el servicio".into())?;
    println!("Servicio quitado.");
    Ok(())
}
