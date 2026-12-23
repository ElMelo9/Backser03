//! Textos para personas: tamaños, duraciones y fechas.

use chrono::{Datelike, NaiveDateTime, Timelike};

pub fn tamano(bytes: u64) -> String {
    const UNIDADES: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut n = bytes as f64;
    let mut u = 0;
    while n >= 1024.0 && u < 4 {
        n /= 1024.0;
        u += 1;
    }
    let s = if u == 0 || n >= 100.0 {
        format!("{n:.0}")
    } else if n >= 10.0 || u < 4 {
        format!("{n:.1}")
    } else {
        format!("{n:.2}")
    };
    format!("{} {}", s.replace('.', ","), UNIDADES[u])
}

pub fn duracion(segundos: u64) -> String {
    match segundos {
        0..=59 => format!("{segundos} s"),
        60..=3599 => {
            let (m, s) = (segundos / 60, segundos % 60);
            if s == 0 || m >= 10 { format!("{m} min") } else { format!("{m} min {s} s") }
        }
        _ => {
            let (h, m) = (segundos / 3600, segundos % 3600 / 60);
            if m == 0 { format!("{h} h") } else { format!("{h} h {m} min") }
        }
    }
}

pub const DIAS: [&str; 7] = ["lunes", "martes", "miércoles", "jueves", "viernes", "sábado", "domingo"];
const MESES: [&str; 12] = ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic"];

/// "hoy, 20:00", "mañana, 03:30", "vie 25 dic, 18:00"
pub fn fecha(f: NaiveDateTime, ahora: NaiveDateTime) -> String {
    let hora = format!("{:02}:{:02}", f.hour(), f.minute());
    match (f.date() - ahora.date()).num_days() {
        0 => format!("hoy, {hora}"),
        1 => format!("mañana, {hora}"),
        -1 => format!("ayer, {hora}"),
        _ => {
            let dia: String = DIAS[f.weekday().num_days_from_monday() as usize].chars().take(3).collect();
            let anio = if f.year() == ahora.year() { String::new() } else { format!(" {}", f.year()) };
            format!("{dia} {} {}{anio}, {hora}", f.day(), MESES[f.month0() as usize])
        }
    }
}

pub fn mayuscula(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|p| p.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// "a, b y c"
pub fn lista(partes: &[String]) -> String {
    match partes {
        [] => String::new(),
        [uno] => uno.clone(),
        [resto @ .., ultimo] => format!("{} y {}", resto.join(", "), ultimo),
    }
}

/// Quita lo que Windows no admite en un nombre de archivo.
pub fn nombre_archivo(nombre: &str) -> String {
    let limpio: String = nombre
        .chars()
        .map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '-' } else { c })
        .take(80)
        .collect();
    let limpio = limpio.trim().trim_end_matches('.').trim();
    if limpio.is_empty() { "Copia".into() } else { limpio.into() }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn tamanos_y_duraciones() {
        assert_eq!(tamano(512), "512 B");
        assert_eq!(tamano(3 * 1024 * 1024 * 1024), "3,0 GB");
        assert_eq!(tamano(860 * 1024 * 1024), "860 MB");
        assert_eq!(duracion(136), "2 min 16 s");
        assert_eq!(duracion(41 * 60 + 10), "41 min");
        assert_eq!(duracion(3600 * 7 + 540), "7 h 9 min");
    }

    #[test]
    fn fechas_relativas() {
        let d = |s| NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap();
        let ahora = d("2026-12-22 16:40");
        assert_eq!(fecha(d("2026-12-22 20:00"), ahora), "hoy, 20:00");
        assert_eq!(fecha(d("2026-12-23 03:30"), ahora), "mañana, 03:30");
        assert_eq!(fecha(d("2026-12-25 18:00"), ahora), "vie 25 dic, 18:00");
        assert_eq!(fecha(d("2027-01-01 00:05"), ahora), "vie 1 ene 2027, 00:05");
    }

    #[test]
    fn nombres_validos_en_windows() {
        assert_eq!(nombre_archivo("Ventas: 2026/12?"), "Ventas- 2026-12-");
        assert_eq!(nombre_archivo(" ... "), "Copia");
    }
}
