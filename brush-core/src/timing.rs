//! Command timing, and formatting dates and times.

use crate::error;

struct StopwatchTime {
    now: std::time::SystemTime,
    self_user: std::time::Duration,
    self_system: std::time::Duration,
    children_user: std::time::Duration,
    children_system: std::time::Duration,
}

impl StopwatchTime {
    #[allow(clippy::unchecked_time_subtraction)]
    fn minus(&self, other: &Self) -> Result<StopwatchTiming, error::Error> {
        let user = (self.self_user - other.self_user) + (self.children_user - other.children_user);
        let system =
            (self.self_system - other.self_system) + (self.children_system - other.children_system);

        Ok(StopwatchTiming {
            wall: self.now.duration_since(other.now)?,
            user,
            system,
        })
    }
}

pub(crate) struct Stopwatch {
    start: StopwatchTime,
}

impl Stopwatch {
    pub fn stop(&self) -> Result<StopwatchTiming, error::Error> {
        let end = get_current_stopwatch_time()?;
        end.minus(&self.start)
    }
}
pub(crate) struct StopwatchTiming {
    pub wall: std::time::Duration,
    pub user: std::time::Duration,
    pub system: std::time::Duration,
}

pub(crate) fn start_timing() -> Result<Stopwatch, error::Error> {
    Ok(Stopwatch {
        start: get_current_stopwatch_time()?,
    })
}

fn get_current_stopwatch_time() -> Result<StopwatchTime, error::Error> {
    let now = std::time::SystemTime::now();
    let (self_user, self_system) = crate::sys::resource::get_self_user_and_system_time()?;
    let (children_user, children_system) =
        crate::sys::resource::get_children_user_and_system_time()?;

    Ok(StopwatchTime {
        now,
        self_user,
        self_system,
        children_user,
        children_system,
    })
}

/// Format the given duration in a non-POSIX-y way.
///
/// # Arguments
///
/// * `duration` - The duration to format.
pub fn format_duration_non_posixly(duration: &std::time::Duration) -> String {
    let minutes = duration.as_secs() / 60;
    let seconds = duration.as_secs() % 60;
    let millis = duration.subsec_millis();
    format!("{minutes}m{seconds}.{millis:03}s")
}

/// Format the given duration in a POSIX-y way.
///
/// # Arguments
///
/// * `duration` - The duration to format.
pub fn format_duration_posixly(duration: &std::time::Duration) -> String {
    let seconds = duration.as_secs();
    let ten_millis = duration.subsec_millis() / 10;
    format!("{seconds}.{ten_millis:02}")
}

/// Converts an instant to local time: the one place that decides what "local" means. That's
/// the zone that `tz`, the value of the shell's `TZ`, names, or else the platform's
/// configuration. A POSIX string that names a DST zone without its rules (e.g. `CET-1CEST`)
/// takes the default rules of the C library, `M3.2.0,M11.1.0`. An empty `TZ`, and a `TZ` that
/// can't be resolved, take what the platform's C library takes (see `sys::env`).
pub(crate) fn to_local(timestamp: jiff::Timestamp, tz: Option<&str>) -> jiff::ZonedDateTime {
    let tz = tz.map(|tz| match tz {
        "" => crate::sys::env::EMPTY_TIME_ZONE,
        tz => tz,
    });
    let default_rules = || format!("{},M3.2.0,M11.1.0", tz.unwrap_or_default());
    let zone = jiff::tz::TimeZone::try_system_with_tz_env(tz.map(str::as_bytes))
        .or_else(|_| jiff::tz::TimeZone::posix(&default_rules()))
        .unwrap_or_else(|_| {
            crate::sys::env::unknown_time_zone_name(tz.unwrap_or_default())
                .map_or(jiff::tz::TimeZone::UTC, |name| named_zone(&name))
        });
    timestamp.to_zoned_datetime(zone)
}

/// Formats a time in seconds since the epoch, as `printf '%(format)T'` does.
///
/// The format is a `strftime`-style format string, and `tz` names the zone as the shell's
/// `TZ` does; an empty format is `%X` and a time outside the range of dates gives `None`.
pub fn format_epoch(seconds: i64, tz: Option<&str>, format: &str) -> Option<String> {
    let timestamp = jiff::Timestamp::from_second(seconds).ok()?;
    let format = if format.is_empty() { "%X" } else { format };
    let format = with_posix_directives(format);
    Some(strftime(&to_local(timestamp, tz), format.as_ref()))
}

/// Returns a zone at offset 0 whose abbreviation is `name`, which may be empty. Its `TZif` data
/// has a version 1 part and a version 2 part, each with one local time type, and no rule after
/// them.
fn named_zone(name: &str) -> jiff::tz::TimeZone {
    let mut part = b"TZif2".to_vec();
    part.extend_from_slice(&[0; 15]);
    for count in [0, 0, 0, 0, 1, name.len() + 1] {
        part.extend_from_slice(&u32::try_from(count).unwrap_or_default().to_be_bytes());
    }
    part.extend_from_slice(&[0; 6]);
    part.extend_from_slice(name.as_bytes());
    part.push(0);
    let data = [part.as_slice(), part.as_slice(), b"\n\n"].concat();
    jiff::tz::TimeZone::tzif(name, &data).unwrap_or(jiff::tz::TimeZone::UTC)
}

/// Formats a date/time with a `strftime`-style format string, as the C library does in
/// the POSIX locale: `%c`, `%x`, `%X`, and `%r` take their POSIX forms, and a directive
/// that can't be rendered is left as written while the rest of the format is still
/// rendered.
pub(crate) fn strftime(datetime: &jiff::ZonedDateTime, format: &str) -> String {
    let config = jiff::fmt::strtime::Config::new()
        .custom(jiff::fmt::strtime::PosixCustom::new())
        .lenient(true);

    // In lenient mode, formatting only fails if writing to the string does, which it can't.
    jiff::fmt::strtime::BrokenDownTime::from(datetime)
        .to_string_with_config(&config, with_zone_abbreviation(datetime, format).as_ref())
        .unwrap_or_default()
}

/// Returns `format` with each `%Z`, also with a `-`, `_`, or `0` flag, replaced by the
/// abbreviation of the zone as the zone has it, such as the `Asia` that glibc takes from an
/// unknown `TZ=Asia/Tokyo`; jiff writes it in upper case.
fn with_zone_abbreviation<'a>(
    datetime: &jiff::ZonedDateTime,
    format: &'a str,
) -> std::borrow::Cow<'a, str> {
    if !format.contains('Z') {
        return std::borrow::Cow::Borrowed(format);
    }
    let info = datetime.time_zone().to_offset_info(datetime.timestamp());
    let abbreviation = info.abbreviation().replace('%', "%%");
    let mut replaced = String::with_capacity(format.len());
    let mut rest = format;
    while let Some(at) = rest.find('%') {
        let (before, directive) = rest.split_at(at);
        replaced.push_str(before);
        let after = directive.get(1..).unwrap_or_default();
        let flags = after.len() - after.trim_start_matches(['-', '_', '0']).len();
        let (flag_text, tail) = after.split_at(flags);
        let mut tail_chars = tail.chars();
        match tail_chars.next() {
            Some('Z') => replaced.push_str(&abbreviation),
            next => {
                replaced.push('%');
                replaced.push_str(flag_text);
                replaced.extend(next);
            }
        }
        rest = tail_chars.as_str();
    }
    replaced.push_str(rest);
    std::borrow::Cow::Owned(replaced)
}

/// Returns `format` with the directives jiff extends strftime with written as the C library
/// writes an unknown directive.
fn with_posix_directives(format: &str) -> std::borrow::Cow<'_, str> {
    rewrite_posix_directives(format, std::env::consts::OS == "macos")
}

/// Rewrites `format` as `with_posix_directives` does for macOS or for the other C libraries.
/// Those directives are `%f`, `%N`, `%Q`, `%q`, the colon forms of `%z`, and on macOS `%P`:
/// macOS drops the `%` and one leading `-`, `_`, or `0` flag, while other systems keep the
/// directive and pad it to its width, not counting any precision digits.
fn rewrite_posix_directives(format: &str, macos: bool) -> std::borrow::Cow<'_, str> {
    let bytes = format.as_bytes();
    let mut out: Option<String> = None;
    let mut copied = 0;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'%' {
            i += 1;
            continue;
        }
        if bytes.get(i + 1) == Some(&b'%') {
            i += 2;
            continue;
        }
        let spec = i + 1;
        let mut end = spec;
        while end < bytes.len()
            && matches!(
                bytes[end],
                b'-' | b'_' | b'0' | b'1'..=b'9' | b'.' | b'#' | b'^' | b':'
            )
        {
            end += 1;
        }
        let extension = end < bytes.len()
            && match bytes[end] {
                b'N' | b'f' | b'Q' | b'q' => true,
                b'P' => macos,
                b'z' => bytes
                    .get(spec..end)
                    .is_some_and(|modifiers| modifiers.contains(&b':')),
                _ => false,
            };
        if !extension {
            i = end.max(spec);
            continue;
        }
        let text = out.get_or_insert_with(String::new);
        if let Some(part) = format.get(copied..i) {
            text.push_str(part);
        }
        append_posix_directive(text, format, i, spec, end, macos);
        i = end + 1;
        copied = i;
    }
    out.map_or(std::borrow::Cow::Borrowed(format), |mut text| {
        if let Some(part) = format.get(copied..) {
            text.push_str(part);
        }
        std::borrow::Cow::Owned(text)
    })
}

/// Appends the replacement for the non-POSIX directive that starts at `start`, with its
/// modifiers between `spec` and `end`.
fn append_posix_directive(
    text: &mut String,
    format: &str,
    start: usize,
    spec: usize,
    end: usize,
    macos: bool,
) {
    let bytes = format.as_bytes();
    if macos {
        let strip = bytes
            .get(spec)
            .is_some_and(|byte| matches!(byte, b'-' | b'_' | b'0'));
        let kept = if strip { spec + 1 } else { spec };
        if let Some(part) = format.get(kept..=end) {
            text.push_str(part);
        }
        return;
    }
    let modifiers = bytes.get(spec..end).unwrap_or_default();
    let mut at = 0;
    let mut zero_flag = false;
    while let Some(&byte) = modifiers.get(at) {
        match byte {
            b'0' if modifiers
                .get(at + 1)
                .is_some_and(|next| next.is_ascii_digit()) =>
            {
                zero_flag = true;
                at += 1;
            }
            b'-' | b'_' | b'0' | b'#' | b'^' => at += 1,
            _ => break,
        }
    }
    let mut width = 0usize;
    let mut digits = 0usize;
    while let Some(&byte) = modifiers.get(at + digits) {
        if !byte.is_ascii_digit() {
            break;
        }
        width = width
            .saturating_mul(10)
            .saturating_add(usize::from(byte - b'0'));
        digits += 1;
    }
    if digits > 0 {
        let precision_len = modifiers
            .iter()
            .position(|&byte| byte == b'.')
            .and_then(|dot| {
                let precision_digits = modifiers
                    .get(dot + 1..)
                    .unwrap_or_default()
                    .iter()
                    .take_while(|byte| byte.is_ascii_digit())
                    .count();
                (precision_digits > 0).then_some(1 + precision_digits)
            })
            .unwrap_or(0);
        let literal_len = (end - start + 1).saturating_sub(precision_len);
        let pad = width.saturating_sub(literal_len);
        let pad_char = if zero_flag { '0' } else { ' ' };
        for _ in 0..pad {
            text.push(pad_char);
        }
    }
    text.push_str("%%");
    if let Some(part) = format.get(spec..=end) {
        text.push_str(part);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn test_format_epoch() {
        assert_eq!(
            format_epoch(0, Some("UTC"), "%F %T").as_deref(),
            Some("1970-01-01 00:00:00")
        );
        assert_eq!(
            format_epoch(3600, Some(""), "").as_deref(),
            Some("01:00:00")
        );
        assert_eq!(format_epoch(i64::MAX, Some("UTC"), "%Y"), None);
    }

    #[test]
    fn format_epoch_writes_non_posix_directives_as_bash_does() {
        let datetime = to_local(jiff::Timestamp::UNIX_EPOCH, Some("UTC"));
        let format = |format: &str, macos: bool| {
            strftime(&datetime, rewrite_posix_directives(format, macos).as_ref())
        };
        assert_eq!(format("[%N|%f|%P|%Q|%q]", true), "[N|f|P|Q|q]");
        assert_eq!(
            format("[%-N|%_N|%0N|%5N|%05N|%_5N|%5.2N|%#N|%^N]", true),
            "[N|N|N|5N|5N|5N|5.2N|#N|^N]"
        );
        assert_eq!(
            format("[%_05N|%0_5N|%00N|%--N|%0-N|%_10.2N]", true),
            "[05N|_5N|0N|-N|-N|10.2N]"
        );
        assert_eq!(format("[%:z|%::z|%:::z|%-:z]", true), "[:z|::z|:::z|:z]");
        assert_eq!(format("[%%N|%%%N|%%%%N]", true), "[%N|%N|%%N]");

        assert_eq!(format("[%N|%f|%P|%Q|%q]", false), "[%N|%f|am|%Q|%q]");
        assert_eq!(
            format("[%-N|%_N|%0N|%5N|%05N|%_5N|%#5N|%#N|%^N]", false),
            "[%-N|%_N|%0N|  %5N|0%05N| %_5N| %#5N|%#N|%^N]"
        );
        assert_eq!(
            format("[%5.2N|%10.2N|%_10.2N|%05.2N]", false),
            "[  %5.2N|      %10.2N|     %_10.2N|0%05.2N]"
        );
        assert_eq!(
            format("[%:z|%::z|%:::z|%-:z]", false),
            "[%:z|%::z|%:::z|%-:z]"
        );
        assert_eq!(format("[%%N|%%%N|%%%%N]", false), "[%N|%%N|%%N]");

        assert_eq!(
            format_epoch(0, Some("UTC"), "[%N|%P]").unwrap_or_default(),
            if std::env::consts::OS == "macos" {
                "[N|P]"
            } else {
                "[%N|am]"
            }
        );
    }

    #[test]
    fn a_named_zone_has_offset_0_and_its_name() {
        let at = |name| jiff::Timestamp::UNIX_EPOCH.to_zoned_datetime(named_zone(name));
        assert_eq!(strftime(&at(""), "[%Z] %z"), "[] +0000");
        assert_eq!(strftime(&at("Asia"), "[%Z] %z"), "[Asia] +0000");
    }

    #[test]
    fn strftime_writes_the_zone_abbreviation_as_it_is() {
        let zone = jiff::tz::TimeZone::posix("Asia0").unwrap();
        let dt = jiff::Timestamp::UNIX_EPOCH.to_zoned_datetime(zone);
        assert_eq!(strftime(&dt, "%Z %%Z %z"), "Asia %Z +0000");
        assert_eq!(strftime(&dt, "%-Z %_Z %0Z"), "Asia Asia Asia");
    }

    #[test]
    fn test_strftime() {
        let dt: jiff::ZonedDateTime = "2024-12-05T13:04:05.789Z[UTC]".parse().unwrap();
        let cases = [
            ("%Y-%m-%d %H:%M:%S", "2024-12-05 13:04:05"),
            ("%c", "Thu Dec  5 13:04:05 2024"),
            ("%x", "12/05/24"),
            ("%X", "13:04:05"),
            ("%r", "01:04:05 PM"),
            ("%Z", "UTC"),
            // Unknown or incomplete directives are left as written, without
            // dropping the rest of the format.
            ("%F %E %v", "2024-12-05 %E %v"),
            ("%F %", "2024-12-05 %"),
        ];
        for (format, expected) in cases {
            assert_eq!(strftime(&dt, format), expected, "format: {format:?}");
        }
    }

    #[test]
    fn test_format_time() {
        assert_eq!(
            format_duration_non_posixly(&Duration::from_millis(0)),
            "0m0.000s"
        );
        assert_eq!(
            format_duration_non_posixly(&Duration::from_millis(1)),
            "0m0.001s"
        );
        assert_eq!(
            format_duration_non_posixly(&Duration::from_millis(123)),
            "0m0.123s"
        );
        assert_eq!(
            format_duration_non_posixly(&Duration::from_millis(1234)),
            "0m1.234s"
        );
        assert_eq!(
            format_duration_non_posixly(&Duration::from_millis(12345)),
            "0m12.345s"
        );
        assert_eq!(
            format_duration_non_posixly(&Duration::from_millis(123_456)),
            "2m3.456s"
        );
        assert_eq!(
            format_duration_non_posixly(&Duration::from_millis(1_234_567)),
            "20m34.567s"
        );

        assert_eq!(
            format_duration_non_posixly(&Duration::from_micros(1)),
            "0m0.000s"
        );
        assert_eq!(
            format_duration_non_posixly(&Duration::from_micros(999)),
            "0m0.000s"
        );
        assert_eq!(
            format_duration_non_posixly(&Duration::from_micros(1001)),
            "0m0.001s"
        );
    }
}
