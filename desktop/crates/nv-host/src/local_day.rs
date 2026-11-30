//! "Today" on the host's own clock (round 5 correction, item 13): `AI USE`'s today count and
//! the status bar's usage today begin at the host's local midnight, not at UTC's.
//!
//! The offset is the host's time zone at that instant (daylight saving included), read from
//! Windows (`SystemTimeToTzSpecificLocalTime` with the current zone), on Unix from
//! `localtime_r` (`tm_gmtoff`); elsewhere it is 0 (UTC).

use nv_core::Timestamp;

const DAY_MS: i64 = 86_400_000;

/// The start of the day holding `now`, on a clock `offset_ms` ahead of UTC.
pub fn day_start_at(now: Timestamp, offset_ms: i64) -> Timestamp {
    let ms = now.unix_millis();
    Timestamp::from_unix_millis(ms - (ms + offset_ms).rem_euclid(DAY_MS))
}

/// The start of the host's local day holding `now`.
pub fn local_day_start(now: Timestamp) -> Timestamp {
    day_start_at(now, local_offset_ms(now))
}

/// How far the host's local clock is ahead of UTC at `at`, in milliseconds (west of Greenwich
/// is negative). 0 when it cannot be read.
#[cfg(windows)]
#[allow(unsafe_code)] // Three conversions between structures this function owns.
pub fn local_offset_ms(at: Timestamp) -> i64 {
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::System::Time::{
        FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime,
    };
    // FILETIME counts 100 ns ticks since 1601-01-01.
    const EPOCH_DIFF_MS: i64 = 11_644_473_600_000;
    let Some(ticks) = at
        .unix_millis()
        .checked_add(EPOCH_DIFF_MS)
        .and_then(|ms| ms.checked_mul(10_000))
        .and_then(|t| u64::try_from(t).ok())
    else {
        return 0;
    };
    let utc_ft = FILETIME {
        dwLowDateTime: (ticks & 0xFFFF_FFFF) as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let zero = SYSTEMTIME {
        wYear: 0,
        wMonth: 0,
        wDayOfWeek: 0,
        wDay: 0,
        wHour: 0,
        wMinute: 0,
        wSecond: 0,
        wMilliseconds: 0,
    };
    let mut utc = zero;
    let mut local = zero;
    let mut local_ft = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    // SAFETY: every pointer is to a local value of the right type that outlives the call; a
    // null zone means "the current time zone".
    let ok = unsafe {
        FileTimeToSystemTime(&utc_ft, &mut utc) != 0
            && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) != 0
            && SystemTimeToFileTime(&local, &mut local_ft) != 0
    };
    if !ok {
        return 0;
    }
    let local_ticks =
        (u64::from(local_ft.dwHighDateTime) << 32) | u64::from(local_ft.dwLowDateTime);
    let diff = i128::from(local_ticks) - i128::from(ticks);
    i64::try_from(diff / 10_000).unwrap_or(0)
}

/// Unix (the macOS port): `localtime_r`'s `tm_gmtoff` for that instant, from the system's time
/// zone (`/etc/localtime`, or `TZ`), daylight saving included. Unverified on a Mac.
#[cfg(unix)]
#[allow(unsafe_code)] // One libc call on two locals this function owns.
pub fn local_offset_ms(at: Timestamp) -> i64 {
    // `time_t` and `c_long` are `i64` on every Mac (and 64-bit Linux).
    let t: libc::time_t = at.unix_millis().div_euclid(1000);
    // SAFETY: `tm` is plain integers (and on macOS a zone name pointer, for which null is a
    // valid value before the call writes it); both pointers are to locals that outlive the
    // call, which is the reentrant form and keeps no reference to them.
    let (ok, gmtoff): (bool, i64) = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        let r = libc::localtime_r(&t, &mut tm);
        (!r.is_null(), tm.tm_gmtoff)
    };
    let off = gmtoff.saturating_mul(1000);
    if ok && off.abs() <= 18 * 3_600_000 {
        off
    } else {
        0
    }
}

#[cfg(not(any(windows, unix)))]
pub fn local_offset_ms(_at: Timestamp) -> i64 {
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_day_starts_at_local_midnight() {
        // 2026-11-25 03:30 UTC.
        let now = Timestamp::from_unix(1_795_577_400);
        let utc_midnight = Timestamp::from_unix(1_795_564_800);
        assert_eq!(day_start_at(now, 0), utc_midnight);
        // Eight hours behind UTC it is still 2026-11-24, 19:30: the day began at 08:00 UTC
        // the day before.
        let west = day_start_at(now, -8 * 3_600_000);
        assert_eq!(west, utc_midnight.add_secs(-16 * 3600));
        // Five and a half hours ahead it is 09:00 on the 25th: began at 18:30 UTC the 24th.
        let east = day_start_at(now, 5 * 3_600_000 + 1_800_000);
        assert_eq!(east, utc_midnight.add_secs(-(5 * 3600 + 1800)));
        // Exactly midnight local is the start of that day.
        assert_eq!(day_start_at(west, -8 * 3_600_000), west);
        // A run at 23:00 local the evening before is not "today" at 01:00 local.
        let at_1am_west = west.add_secs(3600);
        let late_evening = west.add_secs(-3600);
        assert!(late_evening < day_start_at(at_1am_west, -8 * 3_600_000));
    }

    #[test]
    fn the_host_offset_is_a_real_zone_offset() {
        let now = Timestamp::now();
        let off = local_offset_ms(now);
        assert!(off.abs() <= 14 * 3_600_000, "{off}");
        assert_eq!(off % 60_000, 0, "zones are whole minutes: {off}");
        let start = local_day_start(now);
        assert!(start <= now && now.unix_millis() - start.unix_millis() < DAY_MS);
    }
}
