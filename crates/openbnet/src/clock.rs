// SPDX-License-Identifier: GPL-3.0-or-later
//! The time of day where the computer is.

use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long an answer of `date` holds: summer time begins and ends.
const FRESH: Duration = Duration::from_secs(15 * 60);

/// The local time zone's distance from UTC in seconds, from `date`.
pub fn offset() -> i64 {
    static KNOWN: Mutex<Option<(Instant, i64)>> = Mutex::new(None);
    let mut known = KNOWN.lock().unwrap_or_else(|held| held.into_inner());
    if let Some((at, offset)) = *known
        && at.elapsed() < FRESH
    {
        return offset;
    }
    let offset = ask();
    *known = Some((Instant::now(), offset));
    offset
}

fn ask() -> i64 {
    let output = std::process::Command::new("date").arg("+%z").output();
    let zone = output.ok().and_then(|output| String::from_utf8(output.stdout).ok());
    let zone = zone.unwrap_or_default();
    let zone = zone.trim();
    let sign = if zone.starts_with('-') { -1 } else { 1 };
    let digits: String = zone.chars().filter(char::is_ascii_digit).collect();
    let hours: i64 = digits.get(0..2).and_then(|h| h.parse().ok()).unwrap_or(0);
    let minutes: i64 = digits.get(2..4).and_then(|m| m.parse().ok()).unwrap_or(0);
    sign * (hours * 3600 + minutes * 60)
}

/// Minutes since midnight at `time`, in seconds since 1970.
pub fn minutes(time: u64) -> u16 {
    ((time as i64 + offset()).rem_euclid(86_400) / 60) as u16
}

/// "12:57 AM", for minutes since midnight.
pub fn name(minutes: u16) -> String {
    let (hour, minute) = (minutes / 60, minutes % 60);
    let half = if hour < 12 { t!("AM") } else { t!("PM") };
    let whole = format!("{hour:02}");
    let hour = match hour % 12 {
        0 => 12,
        hour => hour,
    };
    // Other languages may use `{whole}`, the hour of the whole day.
    t!(
        "{hour}:{minute} {half}",
        hour = hour,
        minute = format!("{minute:02}"),
        half = half,
        whole = whole
    )
}
