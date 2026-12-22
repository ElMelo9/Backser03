//! Cuándo toca cada copia. Funciones puras: reciben la hora, no la consultan.

use crate::modelo::Horario;
use chrono::{Datelike, Duration, NaiveDateTime, NaiveTime};

pub fn hora(texto: &str) -> Option<NaiveTime> {
    let (h, m) = texto.trim().split_once(':')?;
    if m.len() != 2 {
        return None;
    }
    NaiveTime::from_hms_opt(h.parse().ok()?, m.parse().ok()?, 0)
}

/// Primera fecha programada estrictamente posterior a `desde`.
/// None si no depende del reloj (al conectar el disco).
pub fn siguiente(horario: &Horario, desde: NaiveDateTime) -> Option<NaiveDateTime> {
    match horario {
        Horario::Dias { dias, hora: h } => {
            let h = hora(h)?;
            (0..=7)
                .map(|n| (desde.date() + Duration::days(n)).and_time(h))
                .find(|f| *f > desde && dias[f.weekday().num_days_from_monday() as usize])
        }
        Horario::Horas { cada } => Some(desde + Duration::hours((*cada).max(1) as i64)),
        Horario::Disco => None,
    }
}

/// ¿Hay una copia vencida? `referencia` es la última vez que la tarea arrancó
/// (o cuándo se creó). Si el equipo estuvo apagado varios turnos, solo se hace una copia.
pub fn vencida(horario: &Horario, referencia: NaiveDateTime, ahora: NaiveDateTime) -> bool {
    // Si alguien atrasó el reloj, la referencia queda en el futuro: se espera al turno normal.
    let referencia = referencia.min(ahora);
    siguiente(horario, referencia).is_some_and(|f| f <= ahora)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn d(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()
    }

    fn laborables() -> Horario {
        Horario::Dias { dias: [true, true, true, true, true, false, false], hora: "20:00".into() }
    }

    #[test]
    fn salta_el_fin_de_semana() {
        // 2026-12-25 es viernes
        assert_eq!(siguiente(&laborables(), d("2026-12-25 19:59")), Some(d("2026-12-25 20:00")));
        assert_eq!(siguiente(&laborables(), d("2026-12-25 20:00")), Some(d("2026-12-28 20:00")));
    }

    #[test]
    fn un_solo_dia_vuelve_la_semana_siguiente() {
        let h = Horario::Dias { dias: [false, false, false, false, true, false, false], hora: "18:00".into() };
        assert_eq!(siguiente(&h, d("2026-12-25 18:00")), Some(d("2027-01-01 18:00")));
    }

    #[test]
    fn recupera_una_sola_copia_perdida() {
        let ultima = d("2026-12-21 20:00");
        assert!(!vencida(&laborables(), ultima, d("2026-12-22 19:59")));
        assert!(vencida(&laborables(), ultima, d("2026-12-24 08:00")));
        // Tras hacerla, la referencia avanza y ya no está vencida.
        assert!(!vencida(&laborables(), d("2026-12-24 08:00"), d("2026-12-24 08:01")));
    }

    #[test]
    fn por_horas_y_reloj_atrasado() {
        let h = Horario::Horas { cada: 4 };
        assert!(vencida(&h, d("2026-12-22 08:00"), d("2026-12-22 12:00")));
        assert!(!vencida(&h, d("2027-06-01 08:00"), d("2026-12-22 12:00")));
        assert_eq!(siguiente(&Horario::Disco, d("2026-12-22 12:00")), None);
    }

    #[test]
    fn horas_no_validas() {
        for h in ["", "24:00", "8", "8:5", "aa:bb", "10:60"] {
            assert_eq!(hora(h), None, "{h}");
        }
        assert!(hora("8:05").is_some());
    }
}
