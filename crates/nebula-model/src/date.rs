//! Datas do calendário civil, para as colunas de data das tabelas. São
//! guardadas como `aaaa-mm-dd` e mostradas como `dd/mm/aaaa`.

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Date {
    year: i32,
    month: u8,
    day: u8,
}

const MONTHS: [&str; 12] = [
    "janeiro",
    "fevereiro",
    "março",
    "abril",
    "maio",
    "junho",
    "julho",
    "agosto",
    "setembro",
    "outubro",
    "novembro",
    "dezembro",
];

/// Os meses em inglês, como o Notion escreve no CSV ("December 22, 2026").
const ENGLISH_MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

impl Date {
    pub fn new(year: i32, month: u8, day: u8) -> Option<Self> {
        ((1..=9999).contains(&year)
            && (1..=12).contains(&month)
            && (1..=days_in_month(year, month)).contains(&day))
        .then_some(Self { year, month, day })
    }

    /// `2026-12-22`, `22/12/2026`, `22/12/26` ou `December 22, 2026`. Uma hora
    /// depois da data é ignorada.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        if text.starts_with(|c: char| c.is_ascii_alphabetic()) {
            let mut words = text.split([' ', ',']).filter(|word| !word.is_empty());
            let name = words.next()?.to_ascii_lowercase();
            let month = ENGLISH_MONTHS.iter().position(|month| *month == name)?;
            let day = words.next()?.parse().ok()?;
            let year = words.next()?.parse().ok()?;
            return Self::new(year, month as u8 + 1, day);
        }
        let date = text.split([' ', 'T']).next()?;
        let separator = if date.contains('/') { '/' } else { '-' };
        let parts: Vec<&str> = date.split(separator).collect();
        let [a, b, c] = parts[..] else {
            return None;
        };
        if a.len() == 4 {
            return Self::new(a.parse().ok()?, b.parse().ok()?, c.parse().ok()?);
        }
        let year: i32 = c.parse().ok()?;
        let year = if c.len() == 2 { 2000 + year } else { year };
        Self::new(year, b.parse().ok()?, a.parse().ok()?)
    }

    pub fn year(self) -> i32 {
        self.year
    }

    pub fn month(self) -> u8 {
        self.month
    }

    pub fn day(self) -> u8 {
        self.day
    }

    /// Como é guardada: `2026-12-22`.
    pub fn iso(self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }

    /// Dias desde 1970-01-01 (algoritmo de Howard Hinnant).
    fn days(self) -> i64 {
        let year = i64::from(self.year) - i64::from(self.month <= 2);
        let era = year.div_euclid(400);
        let year_of_era = year.rem_euclid(400);
        let month = (i64::from(self.month) + 9) % 12;
        let day_of_year = (153 * month + 2) / 5 + i64::from(self.day) - 1;
        let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
        era * 146_097 + day_of_era - 719_468
    }

    /// 0 é domingo, 6 é sábado.
    pub fn weekday(self) -> u8 {
        (self.days() + 4).rem_euclid(7) as u8
    }

    pub fn first_of_month(self) -> Self {
        Self { day: 1, ..self }
    }

    pub fn days_in_month(self) -> u8 {
        days_in_month(self.year, self.month)
    }

    /// O dia 1 do mês `delta` meses adiante (ou atrás).
    pub fn shift_month(self, delta: i32) -> Self {
        let months = self.year * 12 + i32::from(self.month) - 1 + delta;
        Self::new(months.div_euclid(12), months.rem_euclid(12) as u8 + 1, 1)
            .unwrap_or(self.first_of_month())
    }

    /// `dezembro de 2026`.
    pub fn month_label(self) -> String {
        format!("{} de {}", MONTHS[usize::from(self.month) - 1], self.year)
    }

    /// As semanas do mês, de domingo a sábado; `None` são dias de outro mês.
    pub fn weeks(self) -> Vec<[Option<Date>; 7]> {
        let first = self.first_of_month();
        let mut weeks = vec![[None; 7]];
        for day in 1..=self.days_in_month() {
            let date = Self { day, ..first };
            let weekday = usize::from(date.weekday());
            if weekday == 0 && day > 1 {
                weeks.push([None; 7]);
            }
            weeks.last_mut().expect("sempre há uma semana")[weekday] = Some(date);
        }
        weeks
    }
}

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:02}/{:02}/{:04}", self.day, self.month, self.year)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_usual_formats() {
        let expected = Date::new(2026, 12, 22);
        for text in [
            "2026-12-22",
            "22/12/2026",
            "22/12/26",
            " 22-12-2026 ",
            "2026-12-22T10:00",
            "December 22, 2026",
        ] {
            assert_eq!(Date::parse(text), expected, "{text}");
        }
        for text in ["", "amanhã", "31/02/2026", "12/2026", "1.5", "13-2026"] {
            assert_eq!(Date::parse(text), None, "{text}");
        }
        assert_eq!(expected.unwrap().to_string(), "22/12/2026");
        assert_eq!(expected.unwrap().iso(), "2026-12-22");
    }

    #[test]
    fn knows_weekdays_and_months() {
        let date = Date::new(2026, 12, 22).unwrap();
        assert_eq!(date.weekday(), 2, "terça");
        assert_eq!(Date::new(1970, 1, 1).unwrap().weekday(), 4, "quinta");
        assert_eq!(Date::new(2024, 2, 29).unwrap().weekday(), 4);
        assert_eq!(date.shift_month(1), Date::new(2027, 1, 1).unwrap());
        assert_eq!(date.shift_month(-12), Date::new(2025, 12, 1).unwrap());
        assert_eq!(date.month_label(), "dezembro de 2026");
        let weeks = date.weeks();
        assert_eq!(weeks.len(), 5);
        assert_eq!(weeks[0][2], Date::new(2026, 12, 1));
        assert_eq!(weeks[0][1], None);
        assert_eq!(weeks[4][4], Date::new(2026, 12, 31));
        // Fevereiro de 2026 começa num domingo e cabe em quatro semanas.
        assert_eq!(Date::new(2026, 2, 5).unwrap().weeks().len(), 4);
    }
}
