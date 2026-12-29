//! Dates and lengths in words. English on every system, like the rest of the app.

use chrono::{DateTime, Local};

pub fn date(moment: &DateTime<Local>, joint: &str) -> String {
    format!("{}{joint}{}", moment.format("%-d %b"), moment.format("%H:%M"))
}

pub fn clock(seconds: f64) -> String {
    let (minutes, seconds) = ((seconds / 60.0) as u64, seconds as u64);
    match minutes {
        0 => format!("{seconds} s"),
        1..60 => format!("{minutes} min"),
        _ => format!("{} h {:02} min", minutes / 60, minutes % 60),
    }
}

/// Read the times in reports, sensor logs and update records.
pub fn moment(text: &str) -> Option<DateTime<Local>> {
    let time = DateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%S%z");
    Some(
        time.or_else(|_| DateTime::parse_from_rfc3339(text))
            .ok()?
            .with_timezone(&Local),
    )
}

pub fn capitalized(text: &str) -> String {
    let mut letters = text.chars();
    letters
        .next()
        .map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_and_dates() {
        let texts = [59.9, 60.0, 3599.0, 4080.0].map(clock);
        assert_eq!(texts, ["59 s", "1 min", "59 min", "1 h 08 min"]);
        let time = moment("2026-12-29T04:20:13+0000").unwrap();
        assert_eq!(Some(time), moment("2026-12-29T04:20:13.000+00:00"));
        assert_eq!(Some(time), moment("2026-12-29T04:20:13Z"));
        assert!(date(&time, " at ").contains(" Dec at "));
        assert_eq!(moment("soon"), None);
    }
}
