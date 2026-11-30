//! Text helpers shared by the three board parsers: HTML entities, HTML to plain text, work mode
//! and pay. Work mode and pay are ports of `src/lib/jobs/actor.ts` (`workModeOf`, `readAmounts`,
//! `salaryOf`) and `boards.ts` (`decode`, `nameOf`).

use std::sync::LazyLock;

use nv_core::{Comp, Currency, WorkMode};
use regex::Regex;

/// Decode HTML character references once: `&amp;` `&lt;` `&#8211;` `&#x2014;` `&rsquo;` ...
/// Unknown names are left as they are. Greenhouse escapes its HTML, so its `content` needs one
/// pass of this before it is HTML again.
pub fn decode_entities(s: &str) -> String {
    decode_with(s, true)
}

/// `decode_with(s, false)` leaves `&lt;` and `&gt;` alone, so plain text never turns into markup.
fn decode_with(s: &str, angle: bool) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        // A reference is short: `&` + up to 10 characters + `;`.
        let semi = tail
            .char_indices()
            .take(12)
            .find(|&(_, c)| c == ';')
            .map(|(i, _)| i);
        let decoded = semi
            .and_then(|end| decode_one(&tail[1..end]).map(|c| (c, end)))
            .filter(|&(c, _)| angle || (c != '<' && c != '>'));
        match decoded {
            Some((c, end)) => {
                out.push(c);
                rest = &tail[end + 1..];
            }
            None => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn decode_one(name: &str) -> Option<char> {
    if let Some(num) = name.strip_prefix('#') {
        let code = match num.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => num.parse::<u32>().ok()?,
        };
        return char::from_u32(code).filter(|&c| c != '\0');
    }
    let c = match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "rsquo" => '\u{2019}',
        "lsquo" => '\u{2018}',
        "ldquo" => '\u{201c}',
        "rdquo" => '\u{201d}',
        "ndash" => '\u{2013}',
        "mdash" => '\u{2014}',
        "bull" => '\u{2022}',
        "middot" => '\u{b7}',
        "hellip" => '\u{2026}',
        "euro" => '\u{20ac}',
        "pound" => '\u{a3}',
        "copy" => '\u{a9}',
        "reg" => '\u{ae}',
        "trade" => '\u{2122}',
        _ => return None,
    };
    Some(c)
}

/// Greenhouse `content`: HTML that was HTML-escaped once more. Decode until it is HTML (at most
/// twice; some boards escape twice), then convert.
pub fn greenhouse_html_to_text(content: &str) -> String {
    let mut html = decode_entities(content);
    if !html.contains('<') && html.contains("&lt;") {
        html = decode_entities(&html);
    }
    html_to_text(&html)
}

/// Board HTML to plain text: no tags, no markdown decoration, no link footnotes, entities
/// decoded, paragraphs on their own lines, at most one blank line in a row.
pub fn html_to_text(html: &str) -> String {
    if html.trim().is_empty() {
        return String::new();
    }
    let rendered = html2text::config::with_decorator(TextOnly)
        .raw_mode(true)
        .allow_width_overflow()
        .no_link_wrapping()
        .string_from_read(html.as_bytes(), 10_000)
        .unwrap_or_else(|_| strip_tags(html));
    // Some boards escape inside their HTML too (`&amp;amp;` in a list item): what is left after
    // rendering is the employer's text, so decode it once more.
    tidy(&decode_with(&rendered, false))
}

/// html2text decorator that emits the literal text only, keeping list bullets (`- `, `1. `):
/// no `**`, `*`, `#`, `[link]` or footnotes.
#[derive(Clone, Debug)]
struct TextOnly;

impl html2text::render::TextDecorator for TextOnly {
    type Annotation = ();

    fn decorate_link_start(&mut self, _url: &str) -> (String, ()) {
        (String::new(), ())
    }
    fn decorate_link_end(&mut self) -> String {
        String::new()
    }
    fn decorate_em_start(&self) -> (String, ()) {
        (String::new(), ())
    }
    fn decorate_em_end(&self) -> String {
        String::new()
    }
    fn decorate_strong_start(&self) -> (String, ()) {
        (String::new(), ())
    }
    fn decorate_strong_end(&self) -> String {
        String::new()
    }
    fn decorate_strikeout_start(&self) -> (String, ()) {
        (String::new(), ())
    }
    fn decorate_strikeout_end(&self) -> String {
        String::new()
    }
    fn decorate_code_start(&self) -> (String, ()) {
        (String::new(), ())
    }
    fn decorate_code_end(&self) -> String {
        String::new()
    }
    fn decorate_preformat_first(&self) {}
    fn decorate_preformat_cont(&self) {}
    fn decorate_image(&mut self, _src: &str, _title: &str) -> (String, ()) {
        (String::new(), ())
    }
    fn header_prefix(&self, _level: usize) -> String {
        String::new()
    }
    fn quote_prefix(&self) -> String {
        String::new()
    }
    fn unordered_item_prefix(&self) -> String {
        "- ".to_string()
    }
    fn ordered_item_prefix(&self, i: i64) -> String {
        format!("{i}. ")
    }
    fn make_subblock_decorator(&self) -> Self {
        TextOnly
    }
}

/// Last-resort tag stripper when html2text refuses the input.
fn strip_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    decode_entities(&out)
}

/// Trim each line, turn no-break spaces into spaces, collapse blank runs.
fn tidy(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut blank = 0usize;
    for line in s.lines() {
        let line = line.replace(['\u{a0}', '\u{200b}'], " ");
        let line = line.trim_end();
        if line.trim().is_empty() {
            blank += 1;
            continue;
        }
        if !out.is_empty() {
            out.push_str(if blank > 0 { "\n\n" } else { "\n" });
        }
        blank = 0;
        out.push_str(line);
    }
    out
}

/// One-line text from a label or title: entities decoded, whitespace collapsed.
pub fn clean_line(s: &str) -> String {
    decode_entities(s)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// A board slug shown as a name when the board does not give one (`boards.ts` `nameOf`):
/// `acme-labs` -> `Acme Labs`.
pub fn name_of(slug: &str) -> String {
    slug.split(['-', '_', '.'])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) => f.to_uppercase().chain(c).collect::<String>(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/* ---------------------------------------------------------------- */
/* Work mode (port of actor.ts `workModeOf`)                         */
/* ---------------------------------------------------------------- */

fn re(pattern: &str) -> Option<Regex> {
    Regex::new(pattern).ok()
}

fn is_match(re: &LazyLock<Option<Regex>>, text: &str) -> bool {
    re.as_ref().is_some_and(|r| r.is_match(text))
}

static WORD_HYBRID: LazyLock<Option<Regex>> = LazyLock::new(|| re(r"\bhybrid\b"));
static WORD_REMOTE: LazyLock<Option<Regex>> =
    LazyLock::new(|| re(r"\b(remote|work from home|wfh|anywhere)\b"));
static WORD_ONSITE: LazyLock<Option<Regex>> =
    LazyLock::new(|| re(r"\b(on-site|onsite|on site|in-office|in office)\b"));
static DESC_HYBRID: LazyLock<Option<Regex>> = LazyLock::new(|| {
    re(
        r"\bhybrid (role|position|working|work|model|schedule|setup|set-up|arrangement|policy|environment)\b|\b\d (days?|x) (a|per) week (in|at) (the|our) office\b",
    )
});
static DESC_REMOTE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    re(
        r"\b(fully|100%|completely|entirely) remote\b|\bremote[- ](first|only)\b|\bthis (is a|role is|position is) remote\b|\bremote (role|position|job)\b|\bwork from anywhere\b",
    )
});
static DESC_ONSITE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    re(
        r"\b(fully|100%) (on-site|onsite|in[- ]office)\b|\bthis (is an?|role is|position is) (on-site|onsite|in[- ]office)\b|\b(on-site|onsite) (role|position|job)\b",
    )
});

fn mode_from_words(text: &str) -> Option<WorkMode> {
    let t = text.to_lowercase();
    if is_match(&WORD_HYBRID, &t) {
        Some(WorkMode::Hybrid)
    } else if is_match(&WORD_REMOTE, &t) {
        Some(WorkMode::Remote)
    } else if is_match(&WORD_ONSITE, &t) {
        Some(WorkMode::Onsite)
    } else {
        None
    }
}

fn mode_from_description(text: &str) -> Option<WorkMode> {
    let t = text.to_lowercase();
    if is_match(&DESC_HYBRID, &t) {
        Some(WorkMode::Hybrid)
    } else if is_match(&DESC_REMOTE, &t) {
        Some(WorkMode::Remote)
    } else if is_match(&DESC_ONSITE, &t) {
        Some(WorkMode::Onsite)
    } else {
        None
    }
}

/// The board's own field first, then clear words in the title and location, then only clear
/// phrases in the description ("hybrid cloud" or "remote-friendly" decide nothing).
pub fn work_mode_of(
    field: &str,
    title: &str,
    location: &str,
    description: &str,
) -> Option<WorkMode> {
    mode_from_words(field)
        .or_else(|| mode_from_words(&format!("{title} · {location}")))
        .or_else(|| mode_from_description(description))
}

/* ---------------------------------------------------------------- */
/* Pay (port of actor.ts `readAmounts` / `salaryOf`)                 */
/* ---------------------------------------------------------------- */

/// How often a posted amount is paid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PayInterval {
    Year,
    Month,
    TwoWeeks,
    Week,
    Hour,
}

impl PayInterval {
    fn per_year(self) -> f64 {
        match self {
            PayInterval::Year => 1.0,
            PayInterval::Month => 12.0,
            PayInterval::TwoWeeks => 26.0,
            PayInterval::Week => 52.0,
            PayInterval::Hour => 2080.0,
        }
    }

    fn suffix(self) -> &'static str {
        match self {
            PayInterval::Year => "",
            PayInterval::Month => "/mo",
            PayInterval::TwoWeeks => "/2wk",
            PayInterval::Week => "/wk",
            PayInterval::Hour => "/hr",
        }
    }

    /// Lever `salaryRange.interval`: `per-year-salary`, `per-month-salary`, `bi-week-salary`,
    /// `per-week-salary`, `per-hour-wage`.
    pub fn from_lever(s: &str) -> Option<PayInterval> {
        let s = s.to_ascii_lowercase();
        if s.contains("bi-week") || s.contains("biweek") {
            Some(PayInterval::TwoWeeks)
        } else if s.contains("year") || s.contains("annual") {
            Some(PayInterval::Year)
        } else if s.contains("month") {
            Some(PayInterval::Month)
        } else if s.contains("week") {
            Some(PayInterval::Week)
        } else if s.contains("hour") {
            Some(PayInterval::Hour)
        } else {
            None
        }
    }

    /// Ashby `interval`: `1 YEAR`, `1 MONTH`, `2 WEEK`, `1 WEEK`, `1 HOUR` (`NONE` is not pay).
    pub fn from_ashby(s: &str) -> Option<PayInterval> {
        let s = s.trim().to_ascii_uppercase();
        let (n, unit) = s.split_once(' ').unwrap_or(("1", s.as_str()));
        match (n.trim(), unit.trim()) {
            ("1", "YEAR") => Some(PayInterval::Year),
            ("1", "MONTH") => Some(PayInterval::Month),
            ("2", "WEEK") => Some(PayInterval::TwoWeeks),
            ("1", "WEEK") => Some(PayInterval::Week),
            ("1", "HOUR") => Some(PayInterval::Hour),
            _ => None,
        }
    }
}

/// ISO code to the currencies ranking compares (others keep their code in `display` only).
pub fn currency_of(code: &str) -> Option<Currency> {
    match code.trim().to_ascii_uppercase().as_str() {
        "USD" | "$" | "US$" => Some(Currency::Usd),
        "EUR" | "€" => Some(Currency::Eur),
        "GBP" | "£" => Some(Currency::Gbp),
        _ => None,
    }
}

fn sign_of(code: &str) -> String {
    match code.trim().to_ascii_uppercase().as_str() {
        "USD" => "$".to_string(),
        "EUR" => "€".to_string(),
        "GBP" => "£".to_string(),
        "" => String::new(),
        other => format!("{other} "),
    }
}

/// `150000` -> `150K`, `34` -> `34`, `34.5` -> `34.50`.
fn short(n: f64) -> String {
    if n >= 1000.0 {
        format!("{}K", (n / 1000.0).round() as u64)
    } else if n.fract().abs() < f64::EPSILON {
        format!("{}", n as u64)
    } else {
        format!("{n:.2}")
    }
}

/// Plausible annual pay: below this or above `MAX_ANNUAL` it is not a salary.
const MIN_ANNUAL: f64 = 5_000.0;
const MAX_ANNUAL: f64 = 10_000_000.0;

/// A posted range to `Comp`: `display` in the posted unit (`$165K – $195K`, `$31 – $38/hr`),
/// `low`/`high` annualised. `code` is an ISO currency code (may be empty).
pub fn comp_from_range(min: f64, max: f64, code: &str, interval: PayInterval) -> Option<Comp> {
    let (lo, hi) = match (min > 0.0, max > 0.0) {
        (true, true) => (min.min(max), min.max(max)),
        (true, false) => (min, min),
        (false, true) => (max, max),
        (false, false) => return None,
    };
    let (low, high) = (lo * interval.per_year(), hi * interval.per_year());
    if !(MIN_ANNUAL..=MAX_ANNUAL).contains(&low) || high > MAX_ANNUAL {
        return None;
    }
    let sign = sign_of(code);
    let suffix = interval.suffix();
    let display = if (lo - hi).abs() < f64::EPSILON {
        format!("{sign}{}{suffix}", short(lo))
    } else {
        format!("{sign}{} – {sign}{}{suffix}", short(lo), short(hi))
    };
    Some(Comp {
        display,
        low: Some(low.round() as u64),
        high: Some(high.round() as u64),
        currency: currency_of(code),
    })
}

/// A currency-marked range such as `$98,000 - $121,000`, `€72,000—€90,000 EUR`, `$240K – $310K`,
/// `118,000 - 142,000 USD`, `$34 – $41 per hour`.
static RANGE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    re(r"(?ix)
        (?P<c1>\b(?:us|ca|au|nz|sg|hk)\$|\$|€|£|\b(?:usd|eur|gbp|cad|aud|sgd)\b)?\s?
        (?P<a>\d{1,3}(?:[,.]\d{3})+|\d+(?:\.\d+)?)\s?(?:(?P<ka>k)\b)?
        \s*(?:-|–|—|to)\s*
        (?P<c2>\b(?:us|ca|au|nz|sg|hk)\$|\$|€|£)?\s?
        (?P<b>\d{1,3}(?:[,.]\d{3})+|\d+(?:\.\d+)?)\s?(?:(?P<kb>k)\b)?
        (?:\s?(?P<c3>\b(?:usd|eur|gbp|cad|aud|sgd)\b))?
    ")
});
static HOURLY: LazyLock<Option<Regex>> =
    LazyLock::new(|| re(r"(?i)^\s*(?:/\s*(?:hr|hour)\b|per hour\b|an hour\b|hourly\b|/h\b)"));
static MONTHLY: LazyLock<Option<Regex>> =
    LazyLock::new(|| re(r"(?i)^\s*(?:/\s*(?:mo|month)\b|per month\b|a month\b|monthly\b)"));

fn amount(digits: &str, k: bool) -> Option<f64> {
    // `98,000` and `72.000` are thousands; `34.50` is a decimal.
    let grouped = digits.len() > 4
        && digits
            .rsplit([',', '.'])
            .next()
            .is_some_and(|last| last.len() == 3)
        && digits.contains([',', '.']);
    let n: f64 = if grouped {
        digits.replace([',', '.'], "").parse().ok()?
    } else {
        digits.replace(',', "").parse().ok()?
    };
    Some(if k { n * 1000.0 } else { n })
}

fn code_of(mark: &str) -> &'static str {
    match mark.to_ascii_lowercase().as_str() {
        "$" | "us$" | "usd" => "USD",
        "€" | "eur" => "EUR",
        "£" | "gbp" => "GBP",
        "ca$" | "cad" => "CAD",
        "au$" | "aud" => "AUD",
        "sg$" | "sgd" => "SGD",
        "nz$" => "NZD",
        "hk$" => "HKD",
        _ => "",
    }
}

/// The first currency-marked pay range in posting text, or `None`.
pub fn comp_from_text(text: &str) -> Option<Comp> {
    let range = RANGE.as_ref()?;
    for caps in range.captures_iter(text) {
        let mark = ["c1", "c2", "c3"]
            .iter()
            .find_map(|n| caps.name(n).map(|m| m.as_str()))
            .unwrap_or("");
        let code = code_of(mark);
        if code.is_empty() {
            continue; // a bare "2 - 3" is not pay
        }
        let (Some(a), Some(b)) = (caps.name("a"), caps.name("b")) else {
            continue;
        };
        let (ka, kb) = (caps.name("ka").is_some(), caps.name("kb").is_some());
        // "$120 - $150K": the K applies to both ends.
        let a_k = ka || (kb && a.as_str().len() <= 3);
        let (Some(lo), Some(hi)) = (amount(a.as_str(), a_k), amount(b.as_str(), kb)) else {
            continue;
        };
        let after = caps.get(0).map(|m| &text[m.end()..]).unwrap_or("");
        let interval = if is_match(&HOURLY, after) {
            PayInterval::Hour
        } else if is_match(&MONTHLY, after) {
            PayInterval::Month
        } else {
            PayInterval::Year
        };
        if interval == PayInterval::Year && hi < 1000.0 {
            continue; // "$5 - $10" with no unit is not a salary
        }
        if let Some(comp) = comp_from_range(lo, hi, code, interval) {
            return Some(comp);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entities_decode_once() {
        assert_eq!(
            decode_entities("a &amp;amp; b &lt;p&gt; &#8211; &#x2014; &rsquo; &bogus; & x"),
            "a &amp; b <p> \u{2013} \u{2014} \u{2019} &bogus; & x"
        );
        assert_eq!(decode_entities("&#0; &#xZZ; &"), "&#0; &#xZZ; &");
    }

    #[test]
    fn greenhouse_content_is_decoded_twice() {
        let content = "&lt;p&gt;Rust &amp;amp; Go&amp;nbsp;now &amp;mdash; ok&lt;/p&gt;";
        assert_eq!(
            greenhouse_html_to_text(content),
            "Rust & Go now \u{2014} ok"
        );
        let triple = "&amp;lt;p&amp;gt;Hello&amp;lt;/p&amp;gt;";
        assert_eq!(greenhouse_html_to_text(triple), "Hello");
    }

    #[test]
    fn html_to_text_is_plain() {
        let t = html_to_text(
            "<h2><strong>About</strong></h2><p>We <em>build</em> <a href=\"https://x.example\">tools</a>.</p><ul><li>One</li><li>Two</li></ul><script>x()</script>",
        );
        assert!(
            !t.contains('<') && !t.contains("**") && !t.contains("[1]"),
            "{t}"
        );
        assert!(
            t.contains("About") && t.contains("We build tools.") && t.contains("One"),
            "{t}"
        );
        assert!(!t.contains("x()"), "{t}");
        assert_eq!(html_to_text("  "), "");
        assert_eq!(
            html_to_text("<ul><li>GVP &amp;amp; MRCT &amp;lt;b&amp;gt;</li></ul>"),
            "- GVP & MRCT &lt;b&gt;"
        );
    }

    #[test]
    fn names_from_slugs() {
        assert_eq!(name_of("acme-labs"), "Acme Labs");
        assert_eq!(name_of("fernway"), "Fernway");
        assert_eq!(clean_line("  Data &amp; Ops \n Lead "), "Data & Ops Lead");
    }

    #[test]
    fn work_mode_matches_actor_ts() {
        // The cases from src/lib/jobs/actor.test.ts.
        assert_eq!(
            work_mode_of("Remote", "Designer", "", ""),
            Some(WorkMode::Remote)
        );
        assert_eq!(
            work_mode_of("on-site", "Designer", "", ""),
            Some(WorkMode::Onsite)
        );
        assert_eq!(
            work_mode_of("", "Designer (Hybrid)", "", ""),
            Some(WorkMode::Hybrid)
        );
        assert_eq!(
            work_mode_of("", "Designer", "Remote, EU", ""),
            Some(WorkMode::Remote)
        );
        assert_eq!(
            work_mode_of(
                "",
                "Designer",
                "Berlin",
                "This is a hybrid role with two office days."
            ),
            Some(WorkMode::Hybrid)
        );
        assert_eq!(
            work_mode_of("", "Designer", "Berlin", "We are fully remote."),
            Some(WorkMode::Remote)
        );
        assert_eq!(
            work_mode_of("", "Designer", "Berlin", "This is an on-site position."),
            Some(WorkMode::Onsite)
        );
        assert_eq!(
            work_mode_of(
                "",
                "Designer",
                "Berlin",
                "We build hybrid cloud tools. Remote-friendly culture."
            ),
            None
        );
        assert_eq!(
            work_mode_of(
                "Engineering and Information Technology",
                "Designer",
                "Berlin",
                ""
            ),
            None
        );
        // Board field spellings.
        assert_eq!(work_mode_of("OnSite", "", "", ""), Some(WorkMode::Onsite));
        assert_eq!(work_mode_of("onsite", "", "", ""), Some(WorkMode::Onsite));
        assert_eq!(work_mode_of("unspecified", "", "", ""), None);
    }

    #[test]
    fn pay_from_ranges() {
        let c = comp_from_range(165_000.0, 195_000.0, "USD", PayInterval::Year).unwrap();
        assert_eq!(c.display, "$165K – $195K");
        assert_eq!(
            (c.low, c.high, c.currency),
            (Some(165_000), Some(195_000), Some(Currency::Usd))
        );
        let h = comp_from_range(31.0, 38.0, "USD", PayInterval::Hour).unwrap();
        assert_eq!(h.display, "$31 – $38/hr");
        assert_eq!(h.high, Some(38 * 2080));
        let cad = comp_from_range(62_000.0, 70_000.0, "CAD", PayInterval::Year).unwrap();
        assert_eq!(cad.display, "CAD 62K – CAD 70K");
        assert_eq!(cad.currency, None);
        let one = comp_from_range(72_000.0, 0.0, "EUR", PayInterval::Year).unwrap();
        assert_eq!(one.display, "€72K");
        assert!(comp_from_range(0.0, 0.0, "USD", PayInterval::Year).is_none());
        assert!(comp_from_range(1.0, 2.0, "USD", PayInterval::Year).is_none());
        assert_eq!(
            PayInterval::from_lever("bi-week-salary"),
            Some(PayInterval::TwoWeeks)
        );
        assert_eq!(
            PayInterval::from_lever("per-hour-wage"),
            Some(PayInterval::Hour)
        );
        assert_eq!(PayInterval::from_ashby("1 YEAR"), Some(PayInterval::Year));
        assert_eq!(PayInterval::from_ashby("NONE"), None);
    }

    #[test]
    fn pay_from_text() {
        let c = comp_from_text("The base range is $98,000 - $121,000 USD, plus a 401k.").unwrap();
        assert_eq!(c.display, "$98K – $121K");
        assert_eq!((c.low, c.high), (Some(98_000), Some(121_000)));
        let k = comp_from_text("Pay: $240K – $310K • Offers Equity").unwrap();
        assert_eq!((k.low, k.high), (Some(240_000), Some(310_000)));
        let code = comp_from_text("is 118,000 - 142,000 USD plus equity").unwrap();
        assert_eq!(code.currency, Some(Currency::Usd));
        assert_eq!(code.low, Some(118_000));
        let eur = comp_from_text("€72,000—€90,000 EUR").unwrap();
        assert_eq!((eur.low, eur.currency), (Some(72_000), Some(Currency::Eur)));
        let gbp = comp_from_text("Salary: £58,000 – £66,000 per year.").unwrap();
        assert_eq!(gbp.display, "£58K – £66K");
        let hourly = comp_from_text("Pay is $34 – $41 per hour.").unwrap();
        assert_eq!(hourly.display, "$34 – $41/hr");
        assert_eq!(hourly.low, Some(34 * 2080));
        let euro_dots = comp_from_text("Gehalt 72.000 - 84.000 EUR").unwrap();
        assert_eq!(euro_dots.high, Some(84_000));
        let cad = comp_from_text("CA$90,000 - CA$100,000").unwrap();
        assert_eq!(cad.currency, None);
        assert!(comp_from_text("Teams of 10 - 20 people, 2 - 3 days a week").is_none());
        assert!(comp_from_text("We serve 10,000 - 20,000 customers").is_none());
        assert!(comp_from_text("Stipend $5 - $10").is_none());
    }
}
