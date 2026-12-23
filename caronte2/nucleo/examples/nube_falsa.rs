//! Servidor que imita Dropbox, Google Drive y Telegram, para probar a mano.
#[path = "../tests/comun/mod.rs"]
mod comun;

fn main() {
    let (base, n) = comun::arrancar();
    println!("{base}");
    let mut vistos = 0;
    loop {
        std::thread::sleep(std::time::Duration::from_millis(300));
        let m = n.lock().unwrap().mensajes.clone();
        m[vistos..].iter().for_each(|x| println!("Telegram: {x}"));
        vistos = m.len();
    }
}
