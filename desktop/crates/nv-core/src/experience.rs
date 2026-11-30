//! The user's level and years of experience (round 4, `nostavio-port-fixes.md` §3.2).
//!
//! - **Years** ([`years_of_experience`]) are counted from the bank's jobs: the identity's
//!   experiences and any other job note, never projects. Months held at the same time count once;
//!   an internship (`intern`, `internship`, `co-op` in the title) counts at half weight. A date
//!   range is read with [`crate::merge::date_range`] (`Mar 2023 – Present`, `2017 – 2021`); a
//!   job whose dates cannot be read adds nothing. `None` when the bank holds nothing at all yet
//!   (no job, no project, no school): the years are unknown, not zero.
//! - **Wanted levels** ([`wanted_levels`]): `Preferences::levels` when the user chose them, else
//!   inferred from the years: under 2 -> Intern, Entry, Mid; 2 to 5 -> Entry, Mid, Senior; 5 to 9
//!   -> Mid, Senior, Staff; more -> Senior and above. Unknown years and no choice: every level.
//! - **Rungs** ([`rung`]): the ladder a level sits on for "one level away". Manager sits beside
//!   Staff, Director beside Principal.
//!
//! Plain rules with defaults; the rule-outs that read them are switched by `MatchRules`.

use crate::types::{Identity, NoteKind, Preferences, ProjectNote, Seniority, Timestamp};

/// The rung of a level on the one ladder the score compares on.
pub fn rung(level: Seniority) -> u8 {
    match level {
        Seniority::Intern => 0,
        Seniority::Entry => 1,
        Seniority::Mid => 2,
        Seniority::Senior => 3,
        Seniority::Staff | Seniority::Manager => 4,
        Seniority::Principal | Seniority::Director => 5,
        Seniority::Executive => 6,
    }
}

/// The years of experience a chosen level stands for, for the experience rule when the user
/// chose their levels: the top of the level's band in the engine's own years-to-level reading
/// (`facts::seniority_of`: under 2 Entry, 2 to 4 Mid, 5 to 7 Senior, 8 or more Staff). Intern 0,
/// Entry 1, Mid 4, Senior and Manager 7, Staff 10, Principal and Director 12, Executive 15. So a
/// user who wants Senior roles keeps a posting asking 8 years (it reads Staff, one level up,
/// which the level rule keeps too) and, with the default margin of 2, not one asking 10.
pub fn level_years(level: Seniority) -> u8 {
    match level {
        Seniority::Intern => 0,
        Seniority::Entry => 1,
        Seniority::Mid => 4,
        Seniority::Senior | Seniority::Manager => 7,
        Seniority::Staff => 10,
        Seniority::Principal | Seniority::Director => 12,
        Seniority::Executive => 15,
    }
}

fn is_internship(title: &str) -> bool {
    let words: Vec<String> = title
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect();
    words
        .iter()
        .any(|w| w == "intern" || w == "internship" || w == "coop")
        || words.windows(2).any(|p| p[0] == "co" && p[1] == "op")
}

/// The user's years of experience from the bank's jobs at `now` (see the module notes), or
/// `None` when the bank is still empty.
pub fn years_of_experience(
    identity: &Identity,
    notes: &[ProjectNote],
    now: Timestamp,
) -> Option<f64> {
    let jobs: Vec<(&str, &str)> = identity
        .experiences
        .iter()
        .map(|e| (e.title.as_str(), e.dates.as_str()))
        .chain(
            notes
                .iter()
                .filter(|n| {
                    n.kind == NoteKind::Job && !identity.experiences.iter().any(|e| e.id == n.id)
                })
                .map(|n| (n.role.as_str(), n.dates.as_str())),
        )
        .collect();
    if jobs.is_empty() && notes.is_empty() && identity.education.is_empty() {
        return None;
    }
    let d = now.inner().date();
    let this_month = i64::from(d.year()) * 12 + i64::from(u8::from(d.month())) - 1;
    // month -> weight (1 for a job, 0.5 for an internship; the larger when both).
    let mut months: std::collections::BTreeMap<i64, f64> = std::collections::BTreeMap::new();
    for (title, dates) in jobs {
        let Some((start, end)) = crate::merge::date_range(dates) else {
            continue;
        };
        let end = end.min(this_month);
        if start > end {
            continue;
        }
        let weight = if is_internship(title) { 0.5 } else { 1.0 };
        // At most 60 years of months, so a wild date costs nothing.
        for m in start.max(end - 720)..=end {
            let w = months.entry(m).or_insert(0.0);
            if weight > *w {
                *w = weight;
            }
        }
    }
    Some(months.values().sum::<f64>() / 12.0)
}

/// The levels inferred from years of experience (see the module notes).
pub fn inferred_levels(years: f64) -> Vec<Seniority> {
    use Seniority::*;
    if years < 2.0 {
        vec![Intern, Entry, Mid]
    } else if years < 5.0 {
        vec![Entry, Mid, Senior]
    } else if years < 9.0 {
        vec![Mid, Senior, Staff]
    } else {
        vec![Senior, Staff, Principal, Manager, Director, Executive]
    }
}

/// The levels the user wants: their own choice, else inferred from `years`; empty when neither
/// is known (every level is wanted).
pub fn wanted_levels(prefs: &Preferences, years: Option<f64>) -> Vec<Seniority> {
    if !prefs.levels.is_empty() {
        let mut v = prefs.levels.clone();
        v.sort();
        v.dedup();
        return v;
    }
    years.map(inferred_levels).unwrap_or_default()
}

/// The years the experience rule compares a posting's ask against: the bank's years, raised to
/// what the highest level the user chose stands for ([`level_years`]; a user who asks for
/// Senior roles is read as ready for what they ask). `None` when neither is known.
pub fn effective_years(prefs: &Preferences, years: Option<f64>) -> Option<f64> {
    let floor = prefs
        .levels
        .iter()
        .map(|l| f64::from(level_years(*l)))
        .fold(None, |m: Option<f64>, y| Some(m.map_or(y, |m| m.max(y))));
    match (years, floor) {
        (Some(y), Some(f)) => Some(y.max(f)),
        (y, f) => y.or(f),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::ExperienceEntry;

    fn job(title: &str, dates: &str) -> ExperienceEntry {
        ExperienceEntry {
            id: crate::jd::slug(title),
            title: title.into(),
            dates: dates.into(),
            ..ExperienceEntry::default()
        }
    }

    fn now() -> Timestamp {
        Timestamp::parse("2026-11-15").unwrap_or_default()
    }

    #[test]
    fn years_count_overlaps_once_and_internships_at_half() {
        let id = Identity {
            experiences: vec![
                job("Engineer", "Jan 2024 – Dec 2025"),
                job("Contractor", "Jan 2025 – Jun 2025"),
                job("Software Intern", "Jun 2023 – Aug 2023"),
            ],
            ..Identity::default()
        };
        let y = years_of_experience(&id, &[], now()).unwrap_or_default();
        assert!((y - (24.0 + 1.5) / 12.0).abs() < 1e-9, "{y}");
        let present = Identity {
            experiences: vec![job("Engineer", "Nov 2025 – Present")],
            ..Identity::default()
        };
        let y = years_of_experience(&present, &[], now()).unwrap_or_default();
        assert!((y - 13.0 / 12.0).abs() < 1e-9, "{y}");
        assert_eq!(years_of_experience(&Identity::default(), &[], now()), None);
    }

    #[test]
    fn levels_from_years_and_choices() {
        use Seniority::*;
        assert_eq!(inferred_levels(0.0), vec![Intern, Entry, Mid]);
        assert_eq!(inferred_levels(3.0), vec![Entry, Mid, Senior]);
        assert_eq!(inferred_levels(6.0), vec![Mid, Senior, Staff]);
        assert!(inferred_levels(12.0).contains(&Principal));
        let chosen = Preferences {
            levels: vec![Senior, Mid],
            ..Preferences::default()
        };
        assert_eq!(wanted_levels(&chosen, Some(0.5)), vec![Mid, Senior]);
        assert!(wanted_levels(&Preferences::default(), None).is_empty());
        assert_eq!(effective_years(&chosen, Some(1.0)), Some(7.0));
        assert_eq!(effective_years(&chosen, Some(9.5)), Some(9.5));
        assert_eq!(effective_years(&Preferences::default(), None), None);
    }
}
