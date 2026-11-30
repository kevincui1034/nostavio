//! JSON document helpers shared by the repositories.

use nv_core::Timestamp;
use rusqlite::{ErrorCode, OptionalExtension, Params};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::{Result, Store, StoreError};

/// serde's messages can quote the offending value (an answer, a bullet). Keep only the
/// category and position so errors and logs never carry row contents.
fn scrub(e: serde_json::Error) -> StoreError {
    let msg = format!(
        "{:?} error at line {} column {}",
        e.classify(),
        e.line(),
        e.column()
    );
    StoreError::Json(<serde_json::Error as serde::de::Error>::custom(msg))
}

pub(crate) fn to_json<T: Serialize>(v: &T) -> Result<String> {
    serde_json::to_string(v).map_err(scrub)
}

pub(crate) fn from_json<T: DeserializeOwned>(s: &str) -> Result<T> {
    serde_json::from_str(s).map_err(scrub)
}

/// The serde string of a unit enum variant (`AppStatus::NeedsYou` -> `needsYou`).
pub(crate) fn enum_str<T: Serialize>(v: &T) -> String {
    serde_json::to_value(v)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

pub(crate) fn ms(t: Timestamp) -> i64 {
    t.unix_millis()
}

pub(crate) fn not_found(kind: &'static str, id: &str) -> StoreError {
    StoreError::NotFound {
        kind,
        id: id.to_string(),
    }
}

/// The SQLite constraint failure, if that is what `e` is.
pub(crate) fn constraint(e: &StoreError) -> Option<rusqlite::ffi::Error> {
    match e {
        StoreError::Sqlite(rusqlite::Error::SqliteFailure(f, _))
            if f.code == ErrorCode::ConstraintViolation =>
        {
            Some(*f)
        }
        _ => None,
    }
}

/// `SQLITE_CONSTRAINT_FOREIGNKEY`.
pub(crate) fn is_foreign_key(e: &StoreError) -> bool {
    constraint(e).is_some_and(|f| f.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_FOREIGNKEY)
}

/// `SQLITE_CONSTRAINT_UNIQUE` or `SQLITE_CONSTRAINT_PRIMARYKEY`.
pub(crate) fn is_unique(e: &StoreError) -> bool {
    constraint(e).is_some_and(|f| {
        f.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE
            || f.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_PRIMARYKEY
    })
}

impl Store {
    /// Rows whose first column is a JSON document.
    pub(crate) fn docs<T: DeserializeOwned, P: Params>(
        &self,
        sql: &str,
        params: P,
    ) -> Result<Vec<T>> {
        let mut stmt = self.conn.prepare_cached(sql)?;
        let rows = stmt.query_map(params, |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(from_json(&row?)?);
        }
        Ok(out)
    }

    /// At most one JSON document.
    pub(crate) fn doc<T: DeserializeOwned, P: Params>(
        &self,
        sql: &str,
        params: P,
    ) -> Result<Option<T>> {
        let mut stmt = self.conn.prepare_cached(sql)?;
        let row: Option<String> = stmt.query_row(params, |r| r.get(0)).optional()?;
        row.map(|s| from_json(&s)).transpose()
    }

    pub(crate) fn exec<P: Params>(&self, sql: &str, params: P) -> Result<usize> {
        Ok(self.conn.prepare_cached(sql)?.execute(params)?)
    }

    /// One integer (counts, maxima).
    pub(crate) fn int<P: Params>(&self, sql: &str, params: P) -> Result<i64> {
        Ok(self
            .conn
            .prepare_cached(sql)?
            .query_row(params, |r| r.get(0))?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_errors_do_not_quote_values() {
        let e = from_json::<u32>("\"my secret answer\"").unwrap_err();
        let text = e.to_string();
        assert!(!text.contains("secret"), "{text}");
        assert!(text.contains("Data"), "{text}");
    }
}
