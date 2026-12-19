use chrono::{DateTime, Local, NaiveDate, TimeZone};

pub(crate) fn parse_positive_usize(value: &str) -> Result<usize, String> {
    value
        .parse::<usize>()
        .ok()
        .filter(|value| *value > 0)
        .ok_or_else(|| "requires a positive integer".to_owned())
}

pub(crate) fn parse_positive_u64(value: &str) -> Result<u64, String> {
    value
        .parse::<u64>()
        .ok()
        .filter(|value| *value > 0)
        .ok_or_else(|| "requires a positive integer".to_owned())
}

pub(crate) fn parse_environment_variable(value: &str) -> Result<String, String> {
    let mut characters = value.chars();
    let valid_first = characters
        .next()
        .is_some_and(|character| character == '_' || character.is_ascii_alphabetic());
    if valid_first
        && characters.all(|character| character == '_' || character.is_ascii_alphanumeric())
    {
        Ok(value.to_owned())
    } else {
        Err("requires an environment variable name".to_owned())
    }
}

pub(crate) fn parse_non_negative_usize(value: &str) -> Result<usize, String> {
    value
        .parse::<usize>()
        .map_err(|_| "requires a non-negative integer".to_owned())
}

pub(crate) use zg_engine::api::context::rg_args::parse_byte_size;

/// Parses epoch milliseconds, local `YYYY-MM-DD`, or RFC 3339 timestamps.
///
/// # Errors
///
/// Returns an error when the value is not a supported time representation.
pub fn parse_modified_time(value: &str) -> Result<u64, String> {
    if value.chars().all(|character| character.is_ascii_digit()) {
        return value
            .parse()
            .map_err(|_| "requires epoch milliseconds or a parseable date".to_owned());
    }
    if let Ok(date) = NaiveDate::parse_from_str(value, "%Y-%m-%d") {
        let local = date
            .and_hms_opt(0, 0, 0)
            .and_then(|time| Local.from_local_datetime(&time).single())
            .ok_or_else(|| "requires epoch milliseconds or a parseable date".to_owned())?;
        return u64::try_from(local.timestamp_millis())
            .map_err(|_| "requires epoch milliseconds or a parseable date".to_owned());
    }
    let parsed = DateTime::parse_from_rfc3339(value)
        .map_err(|_| "requires epoch milliseconds or a parseable date".to_owned())?;
    u64::try_from(parsed.timestamp_millis())
        .map_err(|_| "requires epoch milliseconds or a parseable date".to_owned())
}
