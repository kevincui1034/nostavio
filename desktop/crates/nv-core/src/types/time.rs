//! `Timestamp`: the one time representation used everywhere (core, store, wire, UI).
//!
//! A UTC instant wrapping `time::OffsetDateTime`. On the wire and in SQLite it is an
//! RFC 3339 string in UTC (`2026-11-20T09:15:00Z`). nv-core never reads the clock: the
//! host and the window pass `now` in. `Timestamp::now()` exists only behind the `clock`
//! feature, which binaries enable.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use time::format_description::well_known::Rfc3339;
use time::{OffsetDateTime, UtcOffset};

/// A UTC instant. Ordered, hashable, `Copy`. `Default` is the Unix epoch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
// On the wire it is an RFC 3339 string in UTC.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(type = "string"))]
pub struct Timestamp(OffsetDateTime);

/// A string that is not an RFC 3339 timestamp.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("not an RFC 3339 timestamp: {0}")]
pub struct TimestampError(pub String);

impl Timestamp {
    /// 1970-01-01T00:00:00Z.
    pub const UNIX_EPOCH: Timestamp = Timestamp(OffsetDateTime::UNIX_EPOCH);

    /// The current time. Binaries only (feature `clock`); the engine takes `now` as a parameter.
    #[cfg(feature = "clock")]
    pub fn now() -> Timestamp {
        Timestamp(OffsetDateTime::now_utc())
    }

    /// From any offset; stored as UTC.
    pub fn from_offset(dt: OffsetDateTime) -> Timestamp {
        Timestamp(dt.to_offset(UtcOffset::UTC))
    }

    /// Seconds since the Unix epoch. Out-of-range values clamp to the epoch.
    pub fn from_unix(secs: i64) -> Timestamp {
        OffsetDateTime::from_unix_timestamp(secs)
            .map(Timestamp)
            .unwrap_or(Timestamp::UNIX_EPOCH)
    }

    /// Milliseconds since the Unix epoch. Out-of-range values clamp to the epoch.
    pub fn from_unix_millis(ms: i64) -> Timestamp {
        OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000)
            .map(Timestamp)
            .unwrap_or(Timestamp::UNIX_EPOCH)
    }

    /// Parse RFC 3339 (any offset). A bare date `YYYY-MM-DD` is read as midnight UTC.
    pub fn parse(s: &str) -> Result<Timestamp, TimestampError> {
        let s = s.trim();
        if let Ok(dt) = OffsetDateTime::parse(s, &Rfc3339) {
            return Ok(Timestamp::from_offset(dt));
        }
        let date_fmt = time::macros::format_description!("[year]-[month]-[day]");
        time::Date::parse(s, &date_fmt)
            .map(|d| Timestamp(d.midnight().assume_utc()))
            .map_err(|_| TimestampError(s.to_string()))
    }

    /// The wrapped value (UTC).
    pub fn inner(self) -> OffsetDateTime {
        self.0
    }

    pub fn unix(self) -> i64 {
        self.0.unix_timestamp()
    }

    pub fn unix_millis(self) -> i64 {
        (self.0.unix_timestamp_nanos() / 1_000_000) as i64
    }

    /// RFC 3339 in UTC, e.g. `2026-11-20T09:15:00Z`.
    pub fn to_rfc3339(self) -> String {
        self.0
            .format(&Rfc3339)
            .unwrap_or_else(|_| "1970-01-01T00:00:00Z".to_string())
    }

    /// `YYYY-MM-DD` (UTC).
    pub fn date_string(self) -> String {
        let d = self.0.date();
        format!("{:04}-{:02}-{:02}", d.year(), u8::from(d.month()), d.day())
    }

    pub fn add_secs(self, secs: i64) -> Timestamp {
        Timestamp(self.0.saturating_add(time::Duration::seconds(secs)))
    }

    /// Whole seconds from `earlier` to `self` (negative when `earlier` is later).
    pub fn secs_since(self, earlier: Timestamp) -> i64 {
        (self.0 - earlier.0).whole_seconds()
    }

    /// Compact age for list rows: `now`, `5m`, `2h`, `3d`, `6w`.
    pub fn age_label(self, now: Timestamp) -> String {
        let s = now.secs_since(self).max(0);
        match s {
            0..60 => "now".to_string(),
            60..3_600 => format!("{}m", s / 60),
            3_600..86_400 => format!("{}h", s / 3_600),
            86_400..1_209_600 => format!("{}d", s / 86_400),
            _ => format!("{}w", s / 604_800),
        }
    }
}

impl Default for Timestamp {
    fn default() -> Self {
        Timestamp::UNIX_EPOCH
    }
}

impl fmt::Display for Timestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_rfc3339())
    }
}

impl FromStr for Timestamp {
    type Err = TimestampError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Timestamp::parse(s)
    }
}

impl Serialize for Timestamp {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_rfc3339())
    }
}

impl<'de> Deserialize<'de> for Timestamp {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Timestamp::parse(&s).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc3339_round_trip_in_utc() {
        let t = Timestamp::parse("2026-11-20T10:15:00+01:00").unwrap();
        assert_eq!(t.to_rfc3339(), "2026-11-20T09:15:00Z");
        let json = serde_json::to_string(&t).unwrap();
        assert_eq!(json, "\"2026-11-20T09:15:00Z\"");
        let back: Timestamp = serde_json::from_str(&json).unwrap();
        assert_eq!(back, t);
    }

    #[test]
    fn bare_date_and_ages() {
        let t = Timestamp::parse("2026-11-20").unwrap();
        assert_eq!(t.date_string(), "2026-11-20");
        assert_eq!(t.age_label(t.add_secs(120)), "2m");
        assert_eq!(t.age_label(t.add_secs(7_200)), "2h");
        assert_eq!(t.age_label(t.add_secs(3 * 86_400)), "3d");
        assert_eq!(t.secs_since(t.add_secs(10)), -10);
    }
}
