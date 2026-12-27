//! Local wall-clock time.

use pi_ext_clock::{Civil, Ms};

use crate::config::Clock;

pub fn time(at: Ms, clock: Clock) -> String {
    let civil = local(at);
    match clock {
        Clock::H24 => format!("{:02}:{:02}", civil.hour, civil.minute),
        Clock::H12 => {
            let half = if civil.hour < 12 { "AM" } else { "PM" };
            let hour = (civil.hour + 11) % 12 + 1;
            format!("{hour}:{:02} {half}", civil.minute)
        }
    }
}

pub fn date_time(at: Ms, clock: Clock) -> String {
    let civil = local(at);
    let (year, month, day) = (civil.year, civil.month, civil.day);
    format!("{year:04}-{month:02}-{day:02} {}", time(at, clock))
}

#[cfg(not(windows))]
fn local(at: Ms) -> Civil {
    pi_ext_clock::local_cached().to_civil(at)
}

/// Windows has no zone files, so the shell's clock gives the offset, once per process.
#[cfg(windows)]
fn local(at: Ms) -> Civil {
    static OFFSET: std::sync::OnceLock<i64> = std::sync::OnceLock::new();
    let offset = OFFSET.get_or_init(|| {
        let shell = std::process::Command::new("cmd")
            .args(["/C", "echo %TIME%"])
            .output();
        shell
            .ok()
            .and_then(|out| {
                offset(
                    &String::from_utf8_lossy(&out.stdout),
                    pi_ext_clock::now_ms(),
                )
            })
            .unwrap_or(0)
    });
    Civil::from_unix_secs(at.div_euclid(1_000) + offset)
}

/// Seconds east of UTC, from a local time such as ` 9:05:10.35` at the instant `now`. Zones are
/// multiples of 15 minutes, between UTC-11:45 and UTC+12.
#[cfg(any(windows, test))]
fn offset(time: &str, now: Ms) -> Option<i64> {
    const STEP: i64 = 900;
    const DAY: i64 = 86_400;
    let mut parts = time.trim().split(|c: char| !c.is_ascii_digit());
    let mut next = || parts.next()?.parse::<i64>().ok();
    let local = next()? * 3_600 + next()? * 60 + next()?;
    let ahead = (local - now.div_euclid(1_000)).rem_euclid(DAY);
    let steps = (ahead + STEP / 2) / STEP * STEP % DAY;
    Some(if steps > DAY / 2 { steps - DAY } else { steps })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn twelve_hour_times() {
        let zone = pi_ext_clock::local_cached();
        for (hour, text) in [
            (0, "12:05 AM"),
            (9, "9:05 AM"),
            (12, "12:05 PM"),
            (15, "3:05 PM"),
        ] {
            let at = zone.from_civil(Civil::new(2026, 1, 15, hour, 5, 0));
            assert_eq!(time(at, Clock::H12), text);
            assert_eq!(time(at, Clock::H24), format!("{hour:02}:05"));
            assert_eq!(date_time(at, Clock::H12), format!("2026-01-15 {text}"));
        }
    }

    #[test]
    fn offsets_from_the_shell_clock() {
        // 2025-12-25 22:00:00 UTC.
        let now = 1_766_700_000_000;
        for (time, hours) in [
            ("22:00:00.12\r\n", 0.0),
            ("16:59:58,99", -5.0),
            (" 3:30:01.00", 5.5),
            ("10:00:00.00", 12.0),
            ("10:15:00.00", -11.75),
        ] {
            assert_eq!(offset(time, now), Some((hours * 3_600.0) as i64), "{time}");
        }
        assert_eq!(offset("ECHO is on.", now), None);
    }
}
