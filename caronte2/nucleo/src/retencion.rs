//! Qué copias viejas se borran.

use crate::modelo::Guardar;
use chrono::{Datelike, NaiveDateTime};
use std::collections::HashSet;

/// Devuelve los índices de las copias que sobran. `fechas` son las copias verificadas
/// de un destino. Se conserva la más reciente de cada uno de los últimos N días,
/// semanas y meses que tengan copia, y siempre la última.
pub fn sobrantes(fechas: &[NaiveDateTime], guardar: &Guardar) -> Vec<usize> {
    if guardar.todas || fechas.is_empty() {
        return vec![];
    }
    let mut orden: Vec<usize> = (0..fechas.len()).collect();
    orden.sort_by_key(|&i| std::cmp::Reverse(fechas[i]));
    let mut conservar = HashSet::from([orden[0]]);
    let mut por_periodo = |cuantas: u32, clave: &dyn Fn(NaiveDateTime) -> (i32, u32)| {
        let mut vistos = HashSet::new();
        for &i in &orden {
            if vistos.len() as u32 >= cuantas {
                break;
            }
            if vistos.insert(clave(fechas[i])) {
                conservar.insert(i);
            }
        }
    };
    por_periodo(guardar.diarias, &|f| (f.year(), f.ordinal()));
    por_periodo(guardar.semanales, &|f| (f.iso_week().year(), f.iso_week().week()));
    por_periodo(guardar.mensuales, &|f| (f.year(), f.month()));
    (0..fechas.len()).filter(|i| !conservar.contains(i)).collect()
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use chrono::{Duration, NaiveDate};

    fn guardar(diarias: u32, semanales: u32, mensuales: u32) -> Guardar {
        Guardar { todas: false, diarias, semanales, mensuales }
    }

    fn dias(n: i64) -> Vec<NaiveDateTime> {
        let base = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap().and_hms_opt(20, 0, 0).unwrap();
        (0..n).map(|i| base + Duration::days(i)).collect()
    }

    #[test]
    fn conserva_diarias_semanales_y_mensuales() {
        let f = dias(120);
        let sobran = sobrantes(&f, &guardar(7, 4, 3));
        let quedan: Vec<_> = (0..f.len()).filter(|i| !sobran.contains(i)).map(|i| f[i]).collect();
        assert!(quedan.contains(&f[119]));
        for i in 113..120 {
            assert!(quedan.contains(&f[i]), "falta la diaria {i}");
        }
        let meses: HashSet<_> = quedan.iter().map(|x| x.month()).collect();
        assert!(meses.len() >= 3);
        assert!(quedan.len() <= 14);
    }

    #[test]
    fn nunca_borra_la_ultima() {
        let f = dias(5);
        assert_eq!(sobrantes(&f, &guardar(0, 0, 0)), vec![0, 1, 2, 3]);
        assert!(sobrantes(&f[..1], &guardar(1, 0, 0)).is_empty());
    }

    #[test]
    fn varias_en_un_dia_cuentan_como_una() {
        let b = dias(1)[0];
        let f = vec![b, b + Duration::hours(1), b + Duration::hours(2)];
        assert_eq!(sobrantes(&f, &guardar(7, 0, 0)), vec![0, 1]);
    }

    #[test]
    fn sin_limite_no_borra() {
        assert!(sobrantes(&dias(400), &Guardar { todas: true, ..guardar(1, 0, 0) }).is_empty());
    }
}
