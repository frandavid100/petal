//! Las fechas de Excel, que son días contados desde 1900 o 1904.

/// Días entre el 0 de marzo del año 0 y esa fecha.
fn days(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year
}

fn date(days: i64) -> (i64, i64, i64) {
    let era = days.div_euclid(146_097);
    let of_era = days.rem_euclid(146_097);
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let part = (5 * of_year + 2) / 153;
    let month = if part < 10 { part + 3 } else { part - 9 };
    let year = year + era * 400 + i64::from(month <= 2);
    (year, month, of_year - (153 * part + 2) / 5 + 1)
}

/// El día cero. Excel cree que 1900 fue bisiesto, y de ahí el 30 de diciembre.
fn epoch(old: bool) -> i64 {
    if old {
        days(1904, 1, 1)
    } else {
        days(1899, 12, 30)
    }
}

/// ¿Es un formato de fecha? Solo días enteros: las horas se dejan como número.
pub fn is_date(format: &str) -> bool {
    let mut plain = String::new();
    let (mut quoted, mut chars) = (false, format.chars());
    while let Some(c) = chars.next() {
        match c {
            '"' => quoted = !quoted,
            '\\' | '_' | '*' => {
                chars.next();
            }
            '[' => {
                chars.by_ref().find(|c| *c == ']');
            }
            c if !quoted => plain.push(c.to_ascii_lowercase()),
            _ => {}
        }
    }
    !plain.contains("general") && plain.contains(['y', 'd']) || plain.contains("mmm")
}

pub fn show(raw: &str, old: bool, day_first: bool) -> String {
    let Ok(serial) = raw.trim().parse::<f64>() else {
        return raw.into();
    };
    if serial.fract() != 0.0 || !(1.0..2_958_466.0).contains(&serial) {
        return raw.into();
    }
    let (year, month, day) = date(epoch(old) + serial as i64);
    if day_first {
        format!("{day:02}/{month:02}/{year}")
    } else {
        format!("{year}-{month:02}-{day:02}")
    }
}

/// Una fecha escrita como `31/12/2026` o `2026-12-31`, o el propio número.
pub fn read(typed: &str, old: bool) -> Option<f64> {
    let typed = typed.trim();
    if let Ok(number) = typed.parse::<f64>() {
        return Some(number);
    }
    let parts: Vec<i64> = typed
        .split(['/', '-', '.'])
        .map(|p| p.trim().parse().ok())
        .collect::<Option<_>>()?;
    let [a, b, c] = parts[..] else { return None };
    let (year, month, day) = if a > 31 { (a, b, c) } else { (c, b, a) };
    let year = match year {
        0..=49 => year + 2000,
        50..=99 => year + 1900,
        year => year,
    };
    let serial = days(year, month, day) - epoch(old);
    (date(serial + epoch(old)) == (year, month, day) && serial > 0).then_some(serial as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_go_and_come_back() {
        assert_eq!(show("43831", false, true), "01/01/2020");
        assert_eq!(read("1/1/2020", false), Some(43831.0));
        assert_eq!(read("2020-02-29", false), Some(43890.0));
        assert_eq!(read("30/2/2020", false), None);
        assert_eq!(show("42369", true, false), "2020-01-01");
        assert!(is_date("m/d/yyyy") && is_date("[$-409]mmm\\-yy;@"));
        assert!(!is_date("General") && !is_date("0.0%") && !is_date("#,##0 \"días\""));
    }
}
