//! Entry metadata shared by the formats: time stamps and legacy file name encodings.

use std::borrow::Cow;
use std::fs;
use std::path::Path;
use std::time::SystemTime;

use chrono::{DateTime, Datelike, Local, NaiveDate, TimeZone, Timelike};

/// Converts a wall-clock time without a zone (as ZIP and RAR store it) to a system time.
pub(crate) fn local_time(
    year: i32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
) -> Option<SystemTime> {
    let naive = NaiveDate::from_ymd_opt(year, month, day)?.and_hms_opt(hour, minute, second)?;
    Local.from_local_datetime(&naive).earliest().map(SystemTime::from)
}

/// MS-DOS date and time packed into 32 bits, as UnRAR reports it.
pub(crate) fn dos_time(dos: u32) -> Option<SystemTime> {
    local_time(
        1980 + (dos >> 25) as i32,
        (dos >> 21) & 0x0F,
        (dos >> 16) & 0x1F,
        (dos >> 11) & 0x1F,
        (dos >> 5) & 0x3F,
        (dos & 0x1F) * 2,
    )
}

pub(crate) fn zip_time(dt: zip::DateTime) -> Option<SystemTime> {
    local_time(
        i32::from(dt.year()),
        u32::from(dt.month()),
        u32::from(dt.day()),
        u32::from(dt.hour()),
        u32::from(dt.minute()),
        u32::from(dt.second()),
    )
}

/// Modification time of a file on disk in ZIP form. ZIP covers 1980 to 2107 only.
pub(crate) fn zip_time_of(path: &Path) -> Option<zip::DateTime> {
    let modified = fs::metadata(path).ok()?.modified().ok()?;
    let t: DateTime<Local> = modified.into();
    zip::DateTime::from_date_and_time(
        u16::try_from(t.year()).ok()?,
        t.month() as u8,
        t.day() as u8,
        t.hour() as u8,
        t.minute() as u8,
        t.second() as u8,
    )
    .ok()
}

/// Name of a ZIP entry. Archivers on Russian Windows (including Explorer's "Send to ZIP")
/// write names in CP866 without saying so, while the ZIP standard assumes CP437.
/// `decoded` is the name as the ZIP library read it.
pub(crate) fn zip_name<'a>(raw: &'a [u8], decoded: Cow<'a, str>) -> Cow<'a, str> {
    if raw.is_ascii() {
        return decoded;
    }
    if let Ok(utf8) = std::str::from_utf8(raw) {
        return Cow::Borrowed(utf8);
    }
    if looks_cyrillic(raw) {
        return Cow::Owned(raw.iter().map(|&b| cp866(b)).collect());
    }
    decoded
}

fn is_cp866_letter(b: u8) -> bool {
    matches!(b, 0x80..=0xAF | 0xE0..=0xF1)
}

/// Cyrillic words are runs of high bytes. Western European names have single accented
/// letters between ASCII letters, and those stay CP437.
fn looks_cyrillic(raw: &[u8]) -> bool {
    let high = |b: u8| !b.is_ascii();
    let mut total = 0usize;
    let mut in_runs = 0usize;
    for (i, &b) in raw.iter().enumerate() {
        if !high(b) {
            continue;
        }
        if !is_cp866_letter(b) && b != 0xFC {
            return false;
        }
        total += 1;
        if (i > 0 && high(raw[i - 1])) || raw.get(i + 1).is_some_and(|&n| high(n)) {
            in_runs += 1;
        }
    }
    in_runs * 2 > total
}

fn cp866(b: u8) -> char {
    let code = match b {
        0x00..=0x7F => u32::from(b),
        0x80..=0xAF => 0x0410 + u32::from(b - 0x80),
        0xE0..=0xEF => 0x0440 + u32::from(b - 0xE0),
        0xF0 => 0x0401,
        0xF1 => 0x0451,
        0xFC => 0x2116,
        _ => 0xFFFD,
    };
    char::from_u32(code).unwrap_or('\u{FFFD}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_russian_names_and_keeps_western_ones() {
        // "Отчёт.txt" in CP866.
        let raw = [0x8E, 0xE2, 0xE7, 0xF1, 0xE2, b'.', b't', b'x', b't'];
        assert_eq!(zip_name(&raw, Cow::Borrowed("?")), "Отчёт.txt");
        // "über.txt" in CP437 has one isolated high byte.
        let western = [0x81, b'b', b'e', b'r'];
        assert_eq!(zip_name(&western, Cow::Borrowed("über")), "über");
        assert_eq!(zip_name("тест".as_bytes(), Cow::Borrowed("?")), "тест");
    }
}
