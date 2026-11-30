//! Dates (area A): the résumé reader's date shapes, and a tracker's days.
//!
//! **Shapes** are data (`EffectiveRules::date_formats`, built-in [`BUILTIN_DATE_FORMATS`]): a
//! format is written with the tokens `MMMM`/`MMM` (a month name, full or short, with or without
//! a dot), `MM`/`M` (a month number), `DD`/`D` (a day), `YYYY`, `YY`, `SEASON` (spring,
//! summer, fall, autumn, winter); every other character is itself and a space is any run of
//! spaces. A line "has a date" when one shape, or a range of two (`–`, `—`, `-`, `to`,
//! `until`, `through`), or one and an open end (`Present`, `Current`, `Now`) is in it.
//!
//! **Days** ([`read_day`]) are what a tracker's date column needs: `YYYY-MM-DD`, `MM/DD/YYYY`
//! and `DD/MM/YYYY` (the order told by the caller or by the file, never guessed),
//! `DD.MM.YYYY`, `Mar 14, 2026`, `14 Mar 2026`, `14-Mar-26`, two-digit years (`< 70` is 20xx).

use regex::Regex;

/// The built-in date shapes, as the `RULES` page lists them.
pub const BUILTIN_DATE_FORMATS: &[&str] = &[
    "MMM D, YYYY",
    "D MMM YYYY",
    "MM/DD/YYYY",
    "DD.MM.YYYY",
    "YYYY-MM-DD",
    "MMMM YYYY",
    "MMM YYYY",
    "MMM, YYYY",
    "MMM 'YY",
    "MM/YYYY",
    "MM-YYYY",
    "MM.YYYY",
    "YYYY-MM",
    "YYYY/MM",
    "SEASON YYYY",
    "YYYY",
];

const MONTH_RE: &str = r"(?:jan(?:uary)?|feb(?:ruary)?|mar(?:ch)?|apr(?:il)?|may|june?|july?|aug(?:ust)?|sep(?:t(?:ember)?)?|oct(?:ober)?|nov(?:ember)?|dec(?:ember)?)\.?";

/// One format to a regular-expression fragment (no groups that capture).
fn compile(format: &str) -> String {
    let mut out = String::new();
    let mut rest = format;
    while !rest.is_empty() {
        let (frag, len): (String, usize) = if rest.starts_with("MMMM") {
            (MONTH_RE.to_string(), 4)
        } else if rest.starts_with("MMM") {
            (MONTH_RE.to_string(), 3)
        } else if rest.starts_with("MM") || rest.starts_with('M') {
            (
                "(?:0?[1-9]|1[0-2])".into(),
                if rest.starts_with("MM") { 2 } else { 1 },
            )
        } else if rest.starts_with("DD") || rest.starts_with('D') {
            (
                "(?:0?[1-9]|[12][0-9]|3[01])".into(),
                if rest.starts_with("DD") { 2 } else { 1 },
            )
        } else if rest.starts_with("YYYY") {
            ("(?:19[5-9][0-9]|20[0-9]{2})".into(), 4)
        } else if rest.starts_with("YY") {
            ("[0-9]{2}".into(), 2)
        } else if rest.starts_with("SEASON") {
            ("(?:spring|summer|fall|autumn|winter)".into(), 6)
        } else {
            let c = rest.chars().next().unwrap_or(' ');
            let frag = match c {
                ' ' => r"\s+".to_string(),
                '\'' | '\u{2019}' => "['\u{2019}]".to_string(),
                c => regex::escape(&c.to_string()),
            };
            (frag, c.len_utf8())
        };
        out.push_str(&frag);
        rest = &rest[len..];
    }
    out
}

/// Where a date or a date range sits in a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DateHit {
    pub start: usize,
    pub end: usize,
    /// A range (two ends, or one and `Present`), not a single date.
    pub range: bool,
}

/// The compiled date shapes.
pub struct DateShapes {
    range: Option<Regex>,
    single: Option<Regex>,
}

impl DateShapes {
    /// Compile `formats` (the rules' table; the built-in one when it is empty). A format that
    /// does not compile is skipped.
    pub fn new(formats: &[String]) -> DateShapes {
        let mut fs: Vec<String> = if formats.is_empty() {
            BUILTIN_DATE_FORMATS.iter().map(|s| s.to_string()).collect()
        } else {
            formats.to_vec()
        };
        // Longer shapes first, so `MM/DD/YYYY` wins over `MM/YYYY` and `YYYY` comes last.
        fs.sort_by_key(|f| std::cmp::Reverse(f.len()));
        fs.dedup();
        let frags: Vec<String> = fs
            .iter()
            .map(|f| compile(f))
            .filter(|f| Regex::new(f).is_ok())
            .collect();
        let one = if frags.is_empty() {
            "(?:19[5-9][0-9]|20[0-9]{2})".to_string()
        } else {
            format!("(?:{})", frags.join("|"))
        };
        let open = r"(?:present|current|now|today|ongoing|date)";
        let sep = r"\s*(?:–|—|‒|―|-|~|→|to|until|till|through|thru)\s*";
        let range = format!(r"(?i)\b(?:{one}|{MONTH_RE}){sep}(?:{one}|{open})\b");
        let single = format!(
            r"(?i)\b(?:(?:expected|anticipated|graduated|graduation|class of|since)\s*:?\s*)?{one}"
        );
        // Both compile (every fragment was checked above and the frame is fixed); `None`
        // would only make the reader find no dates.
        DateShapes {
            range: Regex::new(&range).ok(),
            single: Regex::new(&single).ok(),
        }
    }

    /// The first date range in `line`, else the first single date. A single date must end at
    /// a word boundary (`2019` in `2019a` is not a date).
    pub fn find(&self, line: &str) -> Option<DateHit> {
        if let Some(m) = self.range.as_ref().and_then(|r| r.find(line)) {
            return Some(DateHit {
                start: m.start(),
                end: m.end(),
                range: true,
            });
        }
        for m in self.single.iter().flat_map(|r| r.find_iter(line)) {
            let after = line[m.end()..].chars().next();
            if after.is_some_and(char::is_alphanumeric) {
                continue;
            }
            return Some(DateHit {
                start: m.start(),
                end: m.end(),
                range: false,
            });
        }
        None
    }
}

/// A tracker cell read as a day.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DayRead {
    /// `YYYY-MM-DD`.
    Day(String),
    /// Two numbers that could each be the day or the month (`03/04/2026`): `(first, second,
    /// year)`; read with the order the caller or the file gives.
    Ambiguous(u32, u32, i32),
    /// A month without a day (`Mar 2026`): no day can be read.
    MonthOnly,
    /// Not a date.
    No,
}

fn month_number(word: &str) -> Option<u32> {
    const FULL: [&str; 12] = [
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
    let w = word.trim_end_matches('.').to_lowercase();
    if w.len() < 3 {
        return None;
    }
    if w == "sept" {
        return Some(9);
    }
    FULL.iter()
        .position(|m| m.starts_with(&w))
        .map(|i| i as u32 + 1)
}

fn full_year(y: &str) -> Option<i32> {
    let n: i32 = y.parse().ok()?;
    match y.len() {
        4 if (1950..=2100).contains(&n) => Some(n),
        2 => Some(if n < 70 { 2000 + n } else { 1900 + n }),
        _ => None,
    }
}

fn days_in(y: i32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        2 => 28,
        _ => 0,
    }
}

/// `YYYY-MM-DD` when the day exists.
pub fn ymd(y: i32, m: u32, d: u32) -> Option<String> {
    (m >= 1 && d >= 1 && d <= days_in(y, m)).then(|| format!("{y:04}-{m:02}-{d:02}"))
}

static NUMERIC: std::sync::LazyLock<Option<Regex>> = std::sync::LazyLock::new(|| {
    Regex::new(r"^(\d{1,4})([/.\-])(\d{1,2})([/.\-])(\d{1,4})(?:[ T]\d{1,2}:\d{2}(?::\d{2})?(?:\.\d+)?(?:Z|[+-]\d{2}:?\d{2})?)?$").ok()
});
static WORDY: std::sync::LazyLock<Option<Regex>> = std::sync::LazyLock::new(|| {
    Regex::new(r"^(?:[A-Za-z]+,?\s+)?([A-Za-z]{3,9}\.?)\s+(\d{1,2})(?:st|nd|rd|th)?,?\s+(\d{2,4})$")
        .ok()
});
static DAY_FIRST_WORDY: std::sync::LazyLock<Option<Regex>> = std::sync::LazyLock::new(|| {
    Regex::new(r"^(\d{1,2})(?:st|nd|rd|th)?[\s\-]+([A-Za-z]{3,9}\.?),?[\s\-]+(\d{2,4})$").ok()
});
static MONTH_YEAR: std::sync::LazyLock<Option<Regex>> =
    std::sync::LazyLock::new(|| Regex::new(r"^([A-Za-z]{3,9}\.?)\s*,?\s*(\d{4})$").ok());

/// Read one cell as a day. `day_first`: the order of two small numbers, when known.
pub fn read_day(cell: &str, day_first: Option<bool>) -> DayRead {
    let s = cell.trim();
    if s.is_empty() {
        return DayRead::No;
    }
    if let Some(re) = NUMERIC.as_ref()
        && let Some(c) = re.captures(s)
    {
        let (a, b, cpart) = (&c[1], &c[3], &c[5]);
        let (s1, s2) = (&c[2], &c[4]);
        if s1 != s2 {
            return DayRead::No;
        }
        let (Ok(an), Ok(bn)) = (a.parse::<u32>(), b.parse::<u32>()) else {
            return DayRead::No;
        };
        if a.len() == 4 {
            // Year first: always year, month, day.
            let (Some(y), Ok(d)) = (full_year(a), cpart.parse::<u32>()) else {
                return DayRead::No;
            };
            return ymd(y, bn, d).map_or(DayRead::No, DayRead::Day);
        }
        let Some(y) = full_year(cpart) else {
            return DayRead::No;
        };
        // A dotted date is day first (the European form).
        let order = if s1 == "." { Some(true) } else { day_first };
        if an == bn {
            return ymd(y, an, bn).map_or(DayRead::No, DayRead::Day);
        }
        return match order {
            Some(true) => ymd(y, bn, an).map_or(DayRead::No, DayRead::Day),
            Some(false) => ymd(y, an, bn).map_or(DayRead::No, DayRead::Day),
            None if an > 12 && bn <= 12 => ymd(y, bn, an).map_or(DayRead::No, DayRead::Day),
            None if bn > 12 && an <= 12 => ymd(y, an, bn).map_or(DayRead::No, DayRead::Day),
            None if an <= 12 && bn <= 12 => DayRead::Ambiguous(an, bn, y),
            None => DayRead::No,
        };
    }
    if let Some(re) = WORDY.as_ref()
        && let Some(c) = re.captures(s)
        && let (Some(m), Ok(d), Some(y)) =
            (month_number(&c[1]), c[2].parse::<u32>(), full_year(&c[3]))
    {
        return ymd(y, m, d).map_or(DayRead::No, DayRead::Day);
    }
    if let Some(re) = DAY_FIRST_WORDY.as_ref()
        && let Some(c) = re.captures(s)
        && let (Ok(d), Some(m), Some(y)) =
            (c[1].parse::<u32>(), month_number(&c[2]), full_year(&c[3]))
    {
        return ymd(y, m, d).map_or(DayRead::No, DayRead::Day);
    }
    if let Some(re) = MONTH_YEAR.as_ref()
        && let Some(c) = re.captures(s)
        && month_number(&c[1]).is_some()
    {
        return DayRead::MonthOnly;
    }
    DayRead::No
}

/// For a numeric `a/b/yyyy` cell, which of the two small numbers must be the day: `Some(true)`
/// when the first is over 12, `Some(false)` when the second is, `None` otherwise. A column's
/// cells together tell the order of the whole column.
pub fn order_evidence(cell: &str) -> Option<bool> {
    let re = NUMERIC.as_ref()?;
    let c = re.captures(cell.trim())?;
    if &c[2] == "." || c[1].len() == 4 {
        return None;
    }
    let (a, b) = (c[1].parse::<u32>().ok()?, c[3].parse::<u32>().ok()?);
    match (a > 12, b > 12) {
        (true, false) => Some(true),
        (false, true) => Some(false),
        _ => None,
    }
}

/// An Excel serial day number (the 1900 system, or 1904 when the workbook says so) as
/// `YYYY-MM-DD`.
pub fn excel_serial_day(serial: f64, date1904: bool) -> Option<String> {
    if !(1.0..2_958_466.0).contains(&serial) {
        return None;
    }
    // Days since 1970-01-01: 1900 system serial 25569 is 1970-01-01 (Excel's 1900 leap bug is
    // before March 1900 and does not matter for anything a tracker holds).
    let days = serial.floor() as i64 - if date1904 { 24107 } else { 25569 };
    let (y, m, d) = civil_from_days(days);
    ymd(y, m, d)
}

/// Days since 1970-01-01 to a calendar date (Howard Hinnant's algorithm).
fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y as i32, m as u32, d as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(line: &str) -> Option<&str> {
        let s = DateShapes::new(&[]);
        s.find(line).map(|h| &line[h.start..h.end])
    }

    #[test]
    fn shapes_find_ranges_and_single_dates() {
        assert_eq!(
            found("Acme  Jun 2019 – Present"),
            Some("Jun 2019 – Present")
        );
        assert_eq!(found("03/2021 - 11/2022 Acme"), Some("03/2021 - 11/2022"));
        assert_eq!(found("2016 – 2020"), Some("2016 – 2020"));
        assert_eq!(
            found("Sept. 2018 to May 2020"),
            Some("Sept. 2018 to May 2020")
        );
        assert_eq!(found("Jun – Aug 2021"), Some("Jun – Aug 2021"));
        assert_eq!(found("Summer 2022"), Some("Summer 2022"));
        assert_eq!(found("Expected May 2026"), Some("Expected May 2026"));
        assert_eq!(found("Jan '20 – Mar '22"), Some("Jan '20 – Mar '22"));
        assert_eq!(found("B.S. Nursing, 2014"), Some("2014"));
        assert_eq!(found("Grew revenue 40%"), None);
        assert_eq!(found("Python 3.10"), None);
        assert_eq!(found("Marketing lead"), None);
        assert_eq!(found("2019a"), None);
    }

    #[test]
    fn user_shapes_extend() {
        let s = DateShapes::new(&["YYYY.MM".to_string()]);
        let line = "Acme 2019.04 – 2021.10";
        let h = s.find(line).unwrap();
        assert_eq!(&line[h.start..h.end], "2019.04 – 2021.10");
    }

    #[test]
    fn days() {
        assert_eq!(
            read_day("2026-03-14", None),
            DayRead::Day("2026-03-14".into())
        );
        assert_eq!(
            read_day("3/14/2026", None),
            DayRead::Day("2026-03-14".into())
        );
        assert_eq!(
            read_day("14/3/2026", None),
            DayRead::Day("2026-03-14".into())
        );
        assert_eq!(read_day("03/04/2026", None), DayRead::Ambiguous(3, 4, 2026));
        assert_eq!(
            read_day("03/04/2026", Some(true)),
            DayRead::Day("2026-04-03".into())
        );
        assert_eq!(
            read_day("03/04/26", Some(false)),
            DayRead::Day("2026-03-04".into())
        );
        assert_eq!(
            read_day("05/05/2026", None),
            DayRead::Day("2026-05-05".into())
        );
        assert_eq!(
            read_day("14.03.2026", None),
            DayRead::Day("2026-03-14".into())
        );
        assert_eq!(
            read_day("Mar 14, 2026", None),
            DayRead::Day("2026-03-14".into())
        );
        assert_eq!(
            read_day("Saturday, March 14th 2026", None),
            DayRead::Day("2026-03-14".into())
        );
        assert_eq!(
            read_day("14-Mar-26", None),
            DayRead::Day("2026-03-14".into())
        );
        assert_eq!(
            read_day("2026-03-14T09:30:00Z", None),
            DayRead::Day("2026-03-14".into())
        );
        assert_eq!(read_day("Mar 2026", None), DayRead::MonthOnly);
        assert_eq!(read_day("2026-02-30", None), DayRead::No);
        assert_eq!(read_day("soon", None), DayRead::No);
        assert_eq!(order_evidence("14/03/2026"), Some(true));
        assert_eq!(order_evidence("03/14/2026"), Some(false));
        assert_eq!(order_evidence("03/04/2026"), None);
    }

    #[test]
    fn excel_serials() {
        assert_eq!(
            excel_serial_day(46095.0, false).as_deref(),
            Some("2026-03-14")
        );
        assert_eq!(
            excel_serial_day(25569.0, false).as_deref(),
            Some("1970-01-01")
        );
        assert_eq!(excel_serial_day(0.0, false), None);
    }
}
