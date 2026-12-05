//! The package's closed vocabularies, each with the PHP twin's backing values.

use std::borrow::Cow;
use std::fmt;

use enums_for_rust_laravel::Helpers;
use laravel::db::Value;
use laravel::numeric::Decimal;
use laravel::time::civil;
use laravel::time::tz::Offset;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::data::RequestedFilterValue;

/// The SQL comparison a [`OperatorFilter`](crate::filters::OperatorFilter) applies server-side.
///
/// Chosen in code, never read from the request: the wire stays `filter[<name>]=<value>`.
/// [`RequestedOperator`] is the counterpart for the operators a client may pick.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Helpers)]
pub enum FilterOperator {
    /// `=`
    #[serde(rename = "=")]
    Equal,
    /// `!=`
    #[serde(rename = "!=")]
    NotEqual,
    /// `>`
    #[serde(rename = ">")]
    GreaterThan,
    /// `>=`
    #[serde(rename = ">=")]
    GreaterThanOrEqual,
    /// `<`
    #[serde(rename = "<")]
    LessThan,
    /// `<=`
    #[serde(rename = "<=")]
    LessThanOrEqual,
}

impl FilterOperator {
    /// The SQL operator.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Equal => "=",
            Self::NotEqual => "!=",
            Self::GreaterThan => ">",
            Self::GreaterThanOrEqual => ">=",
            Self::LessThan => "<",
            Self::LessThanOrEqual => "<=",
        }
    }
}

/// What a filter's values have to look like before they may reach the database.
///
/// A value of the wrong shape can match no row, so the filter answers with an empty result
/// instead of a driver error (PostgreSQL rejects `garbage` for a uuid or bigint column). The
/// shape also decides how a value binds: Laravel Rust binds typed parameters, so an `Id` binds
/// as `i64`, a `Boolean` as `bool`, a `Uuid` as a UUID, a `Number` as a decimal, a `Date` as a
/// date, a `Timestamp` as an instant and `Text` as text.
///
/// PostgreSQL compares a typed parameter strictly (`timestamp >= text` is an error), so every
/// column that isn't text declares its shape. `Number`, `Date` and `Timestamp` are Rust-only:
/// PHP's PDO sends untyped parameters, which the server casts itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, Helpers)]
#[serde(rename_all = "snake_case")]
pub enum FilterValueShape {
    /// Any string. Guards nothing.
    #[default]
    Text,
    /// A uuid.
    Uuid,
    /// A non-negative integer id that fits a bigint.
    Id,
    /// `true` / `false` / `1` / `0`, in any letter case.
    Boolean,
    /// A decimal number: an optional sign, digits and an optional fraction (`-3`, `19.99`). No
    /// exponent. For integer, decimal and float columns. Rust-only.
    Number,
    /// A calendar date, `YYYY-MM-DD`. For date columns. Rust-only.
    Date,
    /// An instant: a date (midnight), a date and time (`2024-01-01 10:30[:00[.5]]`, `T` or a space
    /// between them) read as UTC, or RFC 3339 with an offset (`2024-01-01T10:30:00+02:00`). For
    /// timestamp and datetime columns. Rust-only.
    Timestamp,
}

impl FilterValueShape {
    /// The backing value: PHP's `text`, `uuid`, `id` or `boolean`, plus the Rust-only
    /// `number`, `date` and `timestamp` shapes PostgreSQL's typed binds need.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Uuid => "uuid",
            Self::Id => "id",
            Self::Boolean => "boolean",
            Self::Number => "number",
            Self::Date => "date",
            Self::Timestamp => "timestamp",
        }
    }

    /// Whether `value` fits this shape.
    pub fn matches(self, value: &str) -> bool {
        match self {
            Self::Text => true,
            Self::Boolean => boolean_spelling(value).is_some(),
            Self::Uuid => is_uuid(value),
            Self::Id => validate_int(value).is_some_and(|int| int >= 0),
            Self::Number => number(value).is_some(),
            Self::Date => date(value).is_some(),
            Self::Timestamp => timestamp(value).is_some(),
        }
    }

    /// A value that [`matches`](Self::matches) this shape, as the column holds it: a real boolean
    /// for [`Boolean`](Self::Boolean), the text unchanged for every other shape.
    pub fn cast(self, value: &str) -> ShapedValue {
        match (self, boolean_spelling(value)) {
            (Self::Boolean, Some(flag)) => ShapedValue::Bool(flag),
            _ => ShapedValue::Text(value.to_owned()),
        }
    }

    /// The bound parameter for a value that matches this shape, or `None` when it doesn't.
    pub(crate) fn bind(self, value: &str) -> Option<Value<'static>> {
        match self {
            Self::Text => Some(Value::Text(Some(value.to_owned().into()))),
            Self::Boolean => boolean_spelling(value).map(|flag| Value::Boolean(Some(flag))),
            Self::Uuid => is_uuid(value)
                .then(|| Uuid::parse_str(value).ok())
                .flatten()
                .map(|uuid| Value::Uuid(Some(uuid))),
            Self::Id => validate_int(value)
                .filter(|int| *int >= 0)
                .map(|int| Value::BigInteger(Some(int))),
            Self::Number => number(value).map(|decimal| Value::Decimal(Some(Cow::Owned(decimal)))),
            Self::Date => date(value).map(|date| Value::Date(Some(date))),
            Self::Timestamp => timestamp(value).map(|instant| Value::Timestamp(Some(instant))),
        }
    }
}

impl fmt::Display for FilterValueShape {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// A value [`FilterValueShape::cast`] produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShapedValue {
    /// The text, unchanged.
    Text(String),
    /// A boolean spelling, as a boolean.
    Bool(bool),
}

/// `true` / `1` or `false` / `0` in any (ASCII) letter case.
fn boolean_spelling(value: &str) -> Option<bool> {
    match value.to_ascii_lowercase().as_str() {
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
}

/// A plain decimal: an optional sign, digits, an optional `.` and fraction; no exponent.
fn number(value: &str) -> Option<Decimal> {
    let digits = value.strip_prefix(['+', '-']).unwrap_or(value);
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let plain = !whole.is_empty()
        && whole.bytes().all(|byte| byte.is_ascii_digit())
        && fraction.bytes().all(|byte| byte.is_ascii_digit())
        && !(digits.contains('.') && fraction.is_empty());
    if plain { value.parse().ok() } else { None }
}

/// A `YYYY-MM-DD` calendar date that exists.
fn date(value: &str) -> Option<civil::Date> {
    let bytes = value.as_bytes();
    let shaped = bytes.len() == 10
        && bytes.iter().enumerate().all(|(index, byte)| match index {
            4 | 7 => *byte == b'-',
            _ => byte.is_ascii_digit(),
        });
    if shaped { value.parse().ok() } else { None }
}

/// An instant: RFC 3339 with an offset, or a date or date-time read as UTC.
fn timestamp(value: &str) -> Option<laravel::time::Timestamp> {
    if let Some(day) = date(value) {
        return Offset::UTC.to_timestamp(day.to_datetime(civil::Time::midnight())).ok();
    }
    let head = value.get(..10).and_then(date)?;
    let separator = value.as_bytes().get(10).copied();
    if !matches!(separator, Some(b'T' | b't' | b' ')) {
        return None;
    }
    if let Ok(instant) = value.replacen(' ', "T", 1).parse::<laravel::time::Timestamp>() {
        return Some(instant);
    }
    let local: civil::DateTime = value
        .get(11..)?
        .parse::<civil::Time>()
        .ok()
        .map(|time| head.to_datetime(time))?;
    Offset::UTC.to_timestamp(local).ok()
}

/// `Str::isUuid`: 8-4-4-4-12 hex digits, any letter case, nothing around them.
fn is_uuid(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 36
        && bytes.iter().enumerate().all(|(index, byte)| match index {
            8 | 13 | 18 | 23 => *byte == b'-',
            _ => byte.is_ascii_hexdigit(),
        })
}

/// PHP's `filter_var($value, FILTER_VALIDATE_INT)`: surrounding spaces, tabs, CR, LF and VT
/// trimmed, an optional sign, then `0` or digits without a leading zero, within `i64`.
fn validate_int(value: &str) -> Option<i64> {
    let trimmed = value.trim_matches([' ', '\t', '\r', '\n', '\x0B']);
    let (negative, digits) = match trimmed.as_bytes().first() {
        Some(b'-') => (true, &trimmed[1..]),
        Some(b'+') => (false, &trimmed[1..]),
        _ => (false, trimmed),
    };
    let bytes = digits.as_bytes();
    if bytes.is_empty() || !bytes.iter().all(u8::is_ascii_digit) || (bytes[0] == b'0' && bytes.len() > 1) {
        return None;
    }
    let magnitude: i128 = digits.parse().ok()?;
    i64::try_from(if negative { -magnitude } else { magnitude }).ok()
}

/// An operator the client may ask for, on a filter that declares it.
///
/// A wire vocabulary, never SQL: the value is the URL token (`filter[status]=not:open`), and it is
/// honoured only when the filter declared it. Anything else is part of the value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Helpers)]
pub enum RequestedOperator {
    /// `is:` equality (a bare value's default).
    #[serde(rename = "is")]
    Is,
    /// `not:` the negation, which also matches NULL.
    #[serde(rename = "not")]
    Not,
    /// `contains:` a substring.
    #[serde(rename = "contains")]
    Contains,
    /// `ncontains:` doesn't contain, which also matches NULL.
    #[serde(rename = "ncontains")]
    NotContains,
    /// `starts:` a prefix.
    #[serde(rename = "starts")]
    StartsWith,
    /// `gt:`
    #[serde(rename = "gt")]
    GreaterThan,
    /// `gte:`
    #[serde(rename = "gte")]
    GreaterThanOrEqual,
    /// `lt:`
    #[serde(rename = "lt")]
    LessThan,
    /// `lte:`
    #[serde(rename = "lte")]
    LessThanOrEqual,
}

impl RequestedOperator {
    /// Every operator, in declaration order.
    pub const ALL: [Self; 9] = [
        Self::Is,
        Self::Not,
        Self::Contains,
        Self::NotContains,
        Self::StartsWith,
        Self::GreaterThan,
        Self::GreaterThanOrEqual,
        Self::LessThan,
        Self::LessThanOrEqual,
    ];

    /// The URL token: `is`, `not`, `contains`, `ncontains`, `starts`, `gt`, `gte`, `lt`, `lte`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Is => "is",
            Self::Not => "not",
            Self::Contains => "contains",
            Self::NotContains => "ncontains",
            Self::StartsWith => "starts",
            Self::GreaterThan => "gt",
            Self::GreaterThanOrEqual => "gte",
            Self::LessThan => "lt",
            Self::LessThanOrEqual => "lte",
        }
    }

    /// The operator a token names, if any.
    pub fn from_token(token: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|operator| operator.as_str() == token)
    }

    /// Split a raw `filter[<name>]` value into the operator it names and the value.
    ///
    /// `allowed` is the whole security boundary: a token outside it is not an operator, and the
    /// whole string comes back as the value. Only the first `:` is read. The operator is `None`
    /// when the request named none, which is not the same as naming `is`.
    pub fn split(raw: &str, allowed: &[Self]) -> RequestedFilterValue {
        let Some((token, rest)) = raw.split_once(':') else {
            return RequestedFilterValue::new(None, raw);
        };
        match Self::from_token(token) {
            Some(operator) if allowed.contains(&operator) => RequestedFilterValue::new(Some(operator), rest),
            _ => RequestedFilterValue::new(None, raw),
        }
    }

    /// Whether this is a LIKE-family operator, which only a text column can answer.
    pub const fn is_partial(self) -> bool {
        matches!(self, Self::Contains | Self::NotContains | Self::StartsWith)
    }

    /// Whether this operator excludes rows rather than selecting them.
    pub const fn is_negation(self) -> bool {
        matches!(self, Self::Not | Self::NotContains)
    }

    /// The fixed SQL operator this maps to, for the comparison family only.
    pub const fn to_filter_operator(self) -> FilterOperator {
        match self {
            Self::Not => FilterOperator::NotEqual,
            Self::GreaterThan => FilterOperator::GreaterThan,
            Self::GreaterThanOrEqual => FilterOperator::GreaterThanOrEqual,
            Self::LessThan => FilterOperator::LessThan,
            Self::LessThanOrEqual => FilterOperator::LessThanOrEqual,
            _ => FilterOperator::Equal,
        }
    }
}

impl fmt::Display for RequestedOperator {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// A sort direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Helpers)]
pub enum SortDirection {
    /// `asc`
    #[serde(rename = "asc")]
    Ascending,
    /// `desc`
    #[serde(rename = "desc")]
    Descending,
}

impl SortDirection {
    /// The direction a sort token names: a leading `-` is descending.
    pub fn from_token(token: &str) -> Self {
        if token.starts_with('-') {
            Self::Descending
        } else {
            Self::Ascending
        }
    }

    /// The SQL keyword: `asc` or `desc`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ascending => "asc",
            Self::Descending => "desc",
        }
    }
}

/// What happens to a filter or sort key that wasn't allow-listed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, Helpers)]
#[serde(rename_all = "snake_case")]
pub enum UnknownParameterMode {
    /// Answer `400 Bad Request`.
    #[default]
    Reject,
    /// Drop the key and apply only the allow-listed ones.
    Ignore,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ints_read_as_filter_validate_int_does() {
        assert_eq!(validate_int(" +5\n"), Some(5));
        assert_eq!(validate_int("-0"), Some(0));
        assert_eq!(validate_int("-9223372036854775808"), Some(i64::MIN));
        assert_eq!(validate_int("9223372036854775808"), None);
        assert_eq!(validate_int("05"), None);
        assert_eq!(validate_int("\u{c}5"), None);
        assert_eq!(validate_int("+"), None);
    }

    #[test]
    fn shapes_bind_as_their_column_type() {
        assert_eq!(FilterValueShape::Id.bind(" 5 "), Some(Value::BigInteger(Some(5))));
        assert_eq!(FilterValueShape::Id.bind("-5"), None);
        assert_eq!(
            FilterValueShape::Boolean.bind("FALSE"),
            Some(Value::Boolean(Some(false)))
        );
        assert!(matches!(
            FilterValueShape::Uuid.bind("A0EEBC99-9C0B-4EF8-BB6D-6BB9BD380A11"),
            Some(Value::Uuid(Some(_)))
        ));
        assert_eq!(FilterValueShape::Uuid.bind("garbage"), None);
        assert_eq!(FilterValueShape::Text.to_string(), "text");
    }

    #[test]
    fn operators_map_to_their_sql_comparison() {
        assert_eq!(RequestedOperator::Not.to_filter_operator(), FilterOperator::NotEqual);
        assert_eq!(RequestedOperator::Contains.to_filter_operator(), FilterOperator::Equal);
        assert_eq!(
            RequestedOperator::from_token("ncontains"),
            Some(RequestedOperator::NotContains)
        );
        assert_eq!(RequestedOperator::from_token("drop"), None);
        assert_eq!(RequestedOperator::LessThanOrEqual.to_string(), "lte");
        assert_eq!(FilterOperator::GreaterThanOrEqual.as_str(), ">=");
        assert_eq!(SortDirection::from_token("--a").as_str(), "desc");
    }
}
