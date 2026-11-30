//! Places (round 3, §4.1): countries and regions read from location lines.
//!
//! [`location_country`] and [`canonical_country`] moved here unchanged from `answers.rs`
//! (which re-exports `location_country`), because the fill planner and the catalog both need
//! them. [`iso_alpha2`] and [`region_of`] are stubs.
//!
//! Owner: A (catalog).

#[rustfmt::skip]
pub(crate) const COUNTRIES: &[(&str, &[&str])] = &[
    ("United States", &["united states", "united states of america", "usa", "us", "u s", "u s a", "america"]),
    ("United Kingdom", &["united kingdom", "uk", "u k", "gb", "gbr", "great britain", "britain", "england", "scotland", "wales", "northern ireland"]),
    ("Canada", &["canada", "ca", "can"]),
    ("Germany", &["germany", "de", "deu", "deutschland"]),
    ("France", &["france", "fr", "fra"]),
    ("Netherlands", &["netherlands", "the netherlands", "nl", "nld", "holland"]),
    ("Ireland", &["ireland", "ie", "irl"]),
    ("Spain", &["spain", "es", "esp"]),
    ("Portugal", &["portugal", "pt", "prt"]),
    ("Italy", &["italy", "it", "ita"]),
    ("Poland", &["poland", "pl", "pol"]),
    ("Sweden", &["sweden", "se", "swe"]),
    ("Denmark", &["denmark", "dk", "dnk"]),
    ("Norway", &["norway", "no", "nor"]),
    ("Finland", &["finland", "fi", "fin"]),
    ("Switzerland", &["switzerland", "ch", "che"]),
    ("Austria", &["austria", "at", "aut"]),
    ("Belgium", &["belgium", "be", "bel"]),
    ("Israel", &["israel", "il", "isr"]),
    ("India", &["india", "in", "ind"]),
    ("Singapore", &["singapore", "sg", "sgp"]),
    ("Japan", &["japan", "jp", "jpn"]),
    ("Australia", &["australia", "au", "aus"]),
    ("New Zealand", &["new zealand", "nz", "nzl"]),
    ("Mexico", &["mexico", "mx", "mex"]),
    ("Brazil", &["brazil", "br", "bra"]),
    ("Argentina", &["argentina", "ar", "arg"]),
];

#[rustfmt::skip]
const US_STATES: &[(&str, &str)] = &[
    ("al", "alabama"), ("ak", "alaska"), ("az", "arizona"), ("ar", "arkansas"),
    ("ca", "california"), ("co", "colorado"), ("ct", "connecticut"), ("de", "delaware"),
    ("dc", "district of columbia"), ("fl", "florida"), ("ga", "georgia"), ("hi", "hawaii"),
    ("id", "idaho"), ("il", "illinois"), ("in", "indiana"), ("ia", "iowa"), ("ks", "kansas"),
    ("ky", "kentucky"), ("la", "louisiana"), ("me", "maine"), ("md", "maryland"),
    ("ma", "massachusetts"), ("mi", "michigan"), ("mn", "minnesota"), ("ms", "mississippi"),
    ("mo", "missouri"), ("mt", "montana"), ("ne", "nebraska"), ("nv", "nevada"),
    ("nh", "new hampshire"), ("nj", "new jersey"), ("nm", "new mexico"), ("ny", "new york"),
    ("nc", "north carolina"), ("nd", "north dakota"), ("oh", "ohio"), ("ok", "oklahoma"),
    ("or", "oregon"), ("pa", "pennsylvania"), ("ri", "rhode island"), ("sc", "south carolina"),
    ("sd", "south dakota"), ("tn", "tennessee"), ("tx", "texas"), ("ut", "utah"),
    ("vt", "vermont"), ("va", "virginia"), ("wa", "washington"), ("wv", "west virginia"),
    ("wi", "wisconsin"), ("wy", "wyoming"),
];

#[rustfmt::skip]
const CITIES: &[(&str, &str)] = &[
    ("new york city", "United States"), ("san francisco", "United States"),
    ("los angeles", "United States"), ("seattle", "United States"), ("austin", "United States"),
    ("boston", "United States"), ("chicago", "United States"),
    ("london", "United Kingdom"), ("manchester", "United Kingdom"), ("edinburgh", "United Kingdom"),
    ("toronto", "Canada"), ("vancouver", "Canada"), ("montreal", "Canada"),
    ("berlin", "Germany"), ("munich", "Germany"), ("hamburg", "Germany"),
    ("paris", "France"), ("amsterdam", "Netherlands"), ("dublin", "Ireland"),
    ("madrid", "Spain"), ("barcelona", "Spain"), ("lisbon", "Portugal"), ("warsaw", "Poland"),
    ("stockholm", "Sweden"), ("copenhagen", "Denmark"), ("zurich", "Switzerland"),
    ("tel aviv", "Israel"), ("bangalore", "India"), ("bengaluru", "India"),
    ("sydney", "Australia"), ("melbourne", "Australia"), ("tokyo", "Japan"),
];

fn plain(s: &str) -> String {
    crate::answers::normalize_question(s)
}

/// A country name or code as written (`US`, `Germany`, `u.s.a.`), as its canonical English
/// name (`United States`).
pub fn canonical_country(s: &str) -> Option<&'static str> {
    let k = plain(s);
    if k.is_empty() {
        return None;
    }
    COUNTRIES
        .iter()
        .find(|(name, aliases)| plain(name) == k || aliases.iter().any(|a| plain(a) == k))
        .map(|(name, _)| *name)
}

/// The country of a location line (`Seattle, WA`, `Berlin, Germany`, `Remote (US)`), reading
/// segments from the end. Two-letter segments are US states first (`CA` is California here).
pub fn location_country(loc: &str) -> Option<&'static str> {
    let segments: Vec<&str> = loc
        .split([',', '(', ')', '/', '|', ';', '·', '–', '—'])
        .flat_map(|s| s.split(" - "))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    for seg in segments.iter().rev() {
        let k = plain(seg);
        if k.len() == 2 && US_STATES.iter().any(|(code, _)| *code == k) {
            return Some("United States");
        }
        if US_STATES.iter().any(|(_, name)| *name == k) {
            return Some("United States");
        }
        if let Some(c) = canonical_country(seg) {
            return Some(c);
        }
        if let Some((_, c)) = CITIES.iter().find(|(city, _)| *city == k) {
            return Some(c);
        }
    }
    None
}

/// ISO 3166-1 alpha-2 codes of the countries in [`COUNTRIES`], by canonical name.
#[rustfmt::skip]
const ISO: &[(&str, &str)] = &[
    ("United States", "US"), ("United Kingdom", "GB"), ("Canada", "CA"), ("Germany", "DE"),
    ("France", "FR"), ("Netherlands", "NL"), ("Ireland", "IE"), ("Spain", "ES"),
    ("Portugal", "PT"), ("Italy", "IT"), ("Poland", "PL"), ("Sweden", "SE"), ("Denmark", "DK"),
    ("Norway", "NO"), ("Finland", "FI"), ("Switzerland", "CH"), ("Austria", "AT"),
    ("Belgium", "BE"), ("Israel", "IL"), ("India", "IN"), ("Singapore", "SG"), ("Japan", "JP"),
    ("Australia", "AU"), ("New Zealand", "NZ"), ("Mexico", "MX"), ("Brazil", "BR"),
    ("Argentina", "AR"),
];

/// Countries the catalog also reads (not used by the fill planner, whose country table is
/// [`COUNTRIES`]): (alpha-2, spellings). Full names and alpha-3 codes only, except where the
/// alpha-2 code is unambiguous in a country field.
#[rustfmt::skip]
const MORE_COUNTRIES: &[(&str, &[&str])] = &[
    ("CZ", &["czech republic", "czechia", "cze"]), ("RO", &["romania", "rou"]),
    ("HU", &["hungary", "hun"]), ("GR", &["greece", "grc"]), ("TR", &["turkey", "turkiye", "tur"]),
    ("AE", &["united arab emirates", "uae", "are"]), ("SA", &["saudi arabia", "sau"]),
    ("ZA", &["south africa", "zaf"]), ("NG", &["nigeria", "nga"]), ("KE", &["kenya", "ken"]),
    ("EG", &["egypt", "egy"]), ("CN", &["china", "chn"]), ("HK", &["hong kong", "hkg"]),
    ("TW", &["taiwan", "twn"]), ("KR", &["south korea", "korea", "kor"]),
    ("PH", &["philippines", "phl"]), ("VN", &["vietnam", "viet nam", "vnm"]),
    ("TH", &["thailand", "tha"]), ("MY", &["malaysia", "mys"]), ("ID", &["indonesia", "idn"]),
    ("PK", &["pakistan", "pak"]), ("CO", &["colombia", "col"]), ("CL", &["chile", "chl"]),
    ("PE", &["peru", "per"]), ("UY", &["uruguay", "ury"]), ("CR", &["costa rica", "cri"]),
    ("EE", &["estonia", "est"]), ("LT", &["lithuania", "ltu"]), ("LV", &["latvia", "lva"]),
    ("UA", &["ukraine", "ukr"]), ("RS", &["serbia", "srb"]), ("HR", &["croatia", "hrv"]),
    ("BG", &["bulgaria", "bgr"]), ("SK", &["slovakia", "svk"]), ("SI", &["slovenia", "svn"]),
    ("LU", &["luxembourg", "lux"]), ("IS", &["iceland", "isl"]),
];

/// The ISO 3166-1 alpha-2 code of a country name or code as written (`United States`, `USA`,
/// `u.s.` -> `US`). `None` when it is not a known country. Owner: A.
pub fn iso_alpha2(country: &str) -> Option<&'static str> {
    if let Some(name) = canonical_country(country) {
        return ISO.iter().find(|(n, _)| *n == name).map(|(_, c)| *c);
    }
    let k = plain(country);
    if k.is_empty() {
        return None;
    }
    MORE_COUNTRIES
        .iter()
        .find(|(code, aliases)| code.eq_ignore_ascii_case(&k) || aliases.iter().any(|a| *a == k))
        .map(|(code, _)| *code)
}

/// The English name of an ISO alpha-2 code these tables know (`DE` -> `Germany`), else the
/// code itself.
pub fn country_name(code: &str) -> String {
    let c = code.trim();
    if let Some((name, _)) = ISO.iter().find(|(_, k)| k.eq_ignore_ascii_case(c)) {
        return (*name).to_string();
    }
    MORE_COUNTRIES
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(c))
        .and_then(|(_, aliases)| aliases.first())
        .map(|a| {
            a.split(' ')
                .map(|w| {
                    let mut ch = w.chars();
                    ch.next()
                        .map(|f| f.to_uppercase().chain(ch).collect::<String>())
                        .unwrap_or_default()
                })
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_else(|| c.to_string())
}

/// The first place of a location line: offices are joined with `;` (`Posting::offices`), and
/// a parenthesised note (`(Hybrid)`) is dropped unless it is all there is.
fn first_place(location: &str) -> &str {
    let first = location.split([';', '|']).next().unwrap_or("").trim();
    match first.split_once('(') {
        Some((head, _)) if !head.trim().is_empty() => head.trim(),
        _ => first,
    }
}

/// The ISO alpha-2 country of a location line: [`location_country`], then the catalog's longer
/// list by full name. `None` when the line names none (`Remote`, `EMEA`).
pub(crate) fn location_iso(location: &str) -> Option<&'static str> {
    let place = first_place(location);
    if let Some(c) = location_country(place).or_else(|| location_country(location)) {
        return iso_alpha2(c);
    }
    location
        .split([',', '(', ')', '/', '|', ';', '·', '-', '–', '—'])
        .map(plain)
        .filter(|s| s.len() > 3)
        .find_map(|seg| {
            MORE_COUNTRIES
                .iter()
                .find(|(_, aliases)| aliases.iter().any(|a| a.len() > 3 && *a == seg))
                .map(|(code, _)| *code)
        })
}

/// `name` (lower case) is a place these tables know by its full name: a country, a US state, a
/// city. Codes and short aliases (`us`, `in`, `it`) are not read, so an ordinary word never is.
/// Round 4: the keyword stop list (`lexicon::is_stop_word`) uses it.
pub fn is_place_name(name: &str) -> bool {
    let k = name.trim().to_lowercase();
    if k.chars().count() <= 3 {
        return false;
    }
    PLACE_NAMES.contains(k.as_str())
}

/// Every name [`is_place_name`] knows, built once: the countries (their names in lower case and
/// their aliases), the US states, the cities and the further countries' aliases.
static PLACE_NAMES: std::sync::LazyLock<std::collections::HashSet<String>> =
    std::sync::LazyLock::new(|| {
        let mut s = std::collections::HashSet::new();
        for (n, aliases) in COUNTRIES {
            s.insert(n.to_lowercase());
            s.extend(aliases.iter().map(|a| a.to_string()));
        }
        s.extend(US_STATES.iter().map(|(_, n)| n.to_string()));
        s.extend(CITIES.iter().map(|(c, _)| c.to_string()));
        for (_, aliases) in MORE_COUNTRIES {
            s.extend(aliases.iter().map(|a| a.to_string()));
        }
        s
    });

/// The ISO alpha-2 codes of every country a location line names (each `;` or `|` separated
/// office, and a parenthesised note such as `Remote (US)`), in order, without repeats. Round 4:
/// the country rule (`rank`) reads a posting's places with it.
pub fn location_isos(location: &str) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for part in location.split([';', '|']) {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let mut found = location_iso(part);
        if found.is_none()
            && let Some((_, inner)) = part.split_once('(')
        {
            found = location_iso(inner.trim_end_matches(')'));
        }
        if let Some(c) = found
            && !out.contains(&c)
        {
            out.push(c);
        }
    }
    out
}

/// Words that say how, not where (`Remote, US`).
const NOT_PLACES: &[&str] = &[
    "remote",
    "hybrid",
    "onsite",
    "on site",
    "anywhere",
    "worldwide",
];

/// The state, province or region in a location line (`Seattle, WA` -> `WA`), as written.
/// `None` when there is none. Owner: A.
pub fn region_of(location: &str) -> Option<String> {
    let mut parts: Vec<&str> = first_place(location)
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    // A trailing country is not the region; a two-letter US state code is a state (`CA`).
    let is_country = |p: &str| {
        let k = plain(p);
        let state_code = k.len() == 2 && US_STATES.iter().any(|(code, _)| *code == k);
        !state_code && (canonical_country(p).is_some() || (p.len() > 3 && iso_alpha2(p).is_some()))
    };
    if parts.last().is_some_and(|p| is_country(p)) {
        if parts.len() == 1 {
            return None;
        }
        parts.pop();
    }
    let last = *parts.last()?;
    let k = plain(last);
    if NOT_PLACES.contains(&k.as_str()) {
        return None;
    }
    let is_state_code = last.len() == 2
        && last.chars().all(|c| c.is_ascii_uppercase())
        && US_STATES.iter().any(|(code, _)| *code == k);
    if parts.len() >= 2 || is_state_code {
        return Some(last.to_string());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moved_country_reading_behaves_as_before() {
        assert_eq!(location_country("Seattle, WA"), Some("United States"));
        assert_eq!(location_country("Berlin, Germany"), Some("Germany"));
        assert_eq!(location_country("Remote (US)"), Some("United States"));
        assert_eq!(location_country("Somewhere"), None);
        assert_eq!(canonical_country("u.s.a."), Some("United States"));
    }
}
