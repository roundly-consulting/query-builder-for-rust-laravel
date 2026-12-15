//! Reads the frozen filter and sort parameters off a query string, the way PHP's `parse_str`
//! (and so Laravel's `$request->query()`) reads them.

use std::collections::HashSet;

use laravel::http::Request;

use crate::config::QueryBuilderConfig;
use crate::data::{FilterInput, FilterScalar, SortParameter};
use crate::enums::SortDirection;

/// A query-string value as PHP holds it: a string, or an ordered array.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PhpValue {
    Str(String),
    Array(Vec<(String, PhpValue)>),
}

impl PhpValue {
    /// PHP's `intval()` of the value: a string's leading integer, an array's emptiness.
    pub(crate) fn intval(&self) -> i64 {
        match self {
            Self::Str(text) => intval(text),
            Self::Array(items) => i64::from(!items.is_empty()),
        }
    }
}

/// PHP's `max_input_vars` default: the parameters past it are never read.
const MAX_INPUT_VARS: usize = 1000;

/// PHP's `max_input_nesting_level` default: a deeper key drops its whole top-level parameter.
const MAX_INPUT_NESTING_LEVEL: usize = 64;

/// The top-level parameters of a query string, in PHP's `parse_str` order and nesting.
///
/// Bounded as PHP bounds `$_GET`: at most [`MAX_INPUT_VARS`] parameters are read, and a key nested
/// deeper than [`MAX_INPUT_NESTING_LEVEL`] removes its top-level parameter, so neither the parse
/// nor the value tree can recurse past that depth.
pub(crate) fn parse_query(raw: &str) -> Vec<(String, PhpValue)> {
    let mut top: Vec<(String, PhpValue)> = Vec::new();
    for (key, value) in form_urlencoded::parse(raw.as_bytes()).take(MAX_INPUT_VARS) {
        let Some((base, segments)) = split_key(&key) else {
            continue;
        };
        if segments.len() > MAX_INPUT_NESTING_LEVEL {
            top.retain(|(existing, _)| *existing != base);
            continue;
        }
        insert(&mut top, &base, &segments, value.into_owned());
    }
    top
}

/// A key's base name and its `[segment]`s; `None` for a key PHP drops.
fn split_key(key: &str) -> Option<(String, Vec<String>)> {
    let key = key.trim_start_matches(' ');
    let (base, mut rest) = match key.find('[') {
        // A `[` without its `]` is no array: PHP reads it (as `_`) into the plain name.
        Some(open) if key[open..].contains(']') => (&key[..open], &key[open..]),
        _ => (key, ""),
    };
    if base.is_empty() {
        return None;
    }
    let mut name: String = base
        .chars()
        .map(|character| {
            if matches!(character, ' ' | '.' | '[') {
                '_'
            } else {
                character
            }
        })
        .collect();
    if rest.is_empty() {
        return Some((name, Vec::new()));
    }

    let mut segments = Vec::new();
    while let Some(after) = rest.strip_prefix('[') {
        // Past the nesting limit the key is dropped anyway: stop collecting.
        if segments.len() > MAX_INPUT_NESTING_LEVEL {
            break;
        }
        let Some(close) = after.find(']') else {
            if segments.is_empty() {
                name.push('_');
                name.push_str(after);
            }
            break;
        };
        segments.push(after[..close].to_owned());
        rest = &after[close + 1..];
    }
    Some((name, segments))
}

/// Set `value` at `base[segments…]`, as PHP does: a repeated key keeps its last value, `[]`
/// appends, and a string in the way becomes an array.
fn insert(entries: &mut Vec<(String, PhpValue)>, key: &str, segments: &[String], value: String) {
    let key = if key.is_empty() {
        // PHP drops a value it can't append: the next index would pass the largest integer.
        let Some(index) = next_index(entries) else {
            return;
        };
        index
    } else {
        key.to_owned()
    };
    let Some((segment, rest)) = segments.split_first() else {
        set(entries, key, PhpValue::Str(value));
        return;
    };
    let position = if let Some(position) = entries.iter().position(|(existing, _)| *existing == key) {
        position
    } else {
        entries.push((key, PhpValue::Array(Vec::new())));
        entries.len() - 1
    };
    if !matches!(entries[position].1, PhpValue::Array(_)) {
        entries[position].1 = PhpValue::Array(Vec::new());
    }
    if let PhpValue::Array(children) = &mut entries[position].1 {
        insert(children, segment, rest, value);
    }
}

fn set(entries: &mut Vec<(String, PhpValue)>, key: String, value: PhpValue) {
    match entries.iter_mut().find(|(existing, _)| *existing == key) {
        Some(entry) => entry.1 = value,
        None => entries.push((key, value)),
    }
}

/// The index `[]` appends at: one past the largest integer key, or 0; `None` when that would
/// pass `i64::MAX`.
fn next_index(entries: &[(String, PhpValue)]) -> Option<String> {
    entries
        .iter()
        .filter_map(|(key, _)| integer_key(key))
        .max()
        .map_or(Some(0), |max| max.checked_add(1))
        .map(|index| index.to_string())
}

/// A key PHP stores as an integer: canonical decimal digits.
fn integer_key(key: &str) -> Option<i64> {
    let digits = key.strip_prefix('-').unwrap_or(key);
    let canonical = !digits.is_empty()
        && digits.bytes().all(|byte| byte.is_ascii_digit())
        && (digits == "0" || !digits.starts_with('0'))
        && key != "-0";
    if canonical { key.parse().ok() } else { None }
}

/// PHP's `intval()` of a string: optional whitespace, then the longest leading number (a sign,
/// digits, a fraction, an exponent); 0 when there is none. A float truncates toward zero and
/// saturates at the integer bounds, an infinite one is 0 (`zend_dval_to_lval_cap`).
fn intval(text: &str) -> i64 {
    let trimmed = text.trim_start_matches([' ', '\t', '\n', '\r', '\x0B', '\x0C']);
    let bytes = trimmed.as_bytes();
    let digits_from = |start: usize| {
        bytes[start..]
            .iter()
            .position(|byte| !byte.is_ascii_digit())
            .map_or(bytes.len(), |offset| start + offset)
    };
    let sign = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
    let mut end = digits_from(sign);
    let integer_digits = end > sign;
    let mut float = false;
    if bytes.get(end) == Some(&b'.') {
        let fraction_end = digits_from(end + 1);
        if integer_digits || fraction_end > end + 1 {
            float = true;
            end = fraction_end;
        }
    }
    if !integer_digits && !float {
        return 0;
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let digits = end + 1 + usize::from(matches!(bytes.get(end + 1), Some(b'+' | b'-')));
        let exponent_end = digits_from(digits);
        if exponent_end > digits {
            float = true;
            end = exponent_end;
        }
    }
    let number = &trimmed[..end];
    if !float && let Ok(integer) = number.parse::<i64>() {
        return integer;
    }
    // A float, or digits past the integer range (PHP reads those as a float too).
    let float: f64 = number.parse().unwrap_or(0.0);
    if float.is_finite() {
        // `as` truncates toward zero and saturates, as PHP's cap does.
        #[allow(clippy::cast_possible_truncation)]
        let integer = float as i64;
        integer
    } else {
        0
    }
}

/// The request's filter and sort parameters, read once and normalised.
///
/// Values are capped (`limits.max_filter_values` items, `limits.max_value_length` characters
/// each), a comma splits a value into a list, and one level of array nesting is flattened.
/// `true` / `false` stay text: only the filters that hold booleans read them as booleans.
#[derive(Clone, Debug)]
pub struct QueryBuilderRequest {
    filters: Vec<(String, PhpValue)>,
    sort: Option<String>,
    max_filter_values: usize,
    max_value_length: usize,
    max_sorts: usize,
}

impl QueryBuilderRequest {
    /// Read a raw (still percent-encoded) query string with the application's settings.
    pub fn parse(raw_query: &str) -> Self {
        Self::parse_with(raw_query, &QueryBuilderConfig::current())
    }

    /// Read a raw query string with the given settings.
    pub fn parse_with(raw_query: &str, config: &QueryBuilderConfig) -> Self {
        let mut filters = Vec::new();
        let mut sort = None;
        for (name, value) in parse_query(raw_query) {
            if name == config.filter_parameter() {
                filters = match value {
                    PhpValue::Array(items) => items,
                    PhpValue::Str(_) => Vec::new(),
                };
            } else if name == config.sort_parameter() {
                sort = match value {
                    PhpValue::Str(text) => Some(text),
                    PhpValue::Array(_) => None,
                };
            }
        }

        Self {
            filters,
            sort,
            max_filter_values: config.max_filter_values.max(1),
            max_value_length: config.max_value_length.max(1),
            max_sorts: config.max_sorts.max(1),
        }
    }

    /// Read the request's query string with the application's settings.
    pub fn from_request(request: &Request) -> Self {
        Self::parse(request.uri().query().unwrap_or_default())
    }

    /// The filter keys the request names, in request order.
    pub fn filter_keys(&self) -> Vec<String> {
        self.filters.iter().map(|(name, _)| name.clone()).collect()
    }

    /// The normalised filter values, keyed by request name, in request order.
    pub fn filters(&self) -> Vec<(String, FilterInput)> {
        self.filters
            .iter()
            .map(|(name, value)| (name.clone(), self.normalize(value)))
            .collect()
    }

    /// The normalised value of one filter, if the request names it.
    pub fn filter(&self, name: &str) -> Option<FilterInput> {
        self.filters
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| self.normalize(value))
    }

    /// The requested sorts in order; a repeated property keeps its first occurrence. Not capped:
    /// only the builder knows which sorts count towards `limits.max_sorts`.
    pub fn sorts(&self) -> Vec<SortParameter> {
        let Some(raw) = self.sort.as_deref().filter(|raw| !raw.is_empty()) else {
            return Vec::new();
        };
        let mut seen = HashSet::new();
        raw.split(',')
            .filter(|token| !token.is_empty())
            .filter_map(|token| {
                let property = token.trim_start_matches('-');
                seen.insert(property.to_owned()).then(|| SortParameter {
                    property: property.to_owned(),
                    direction: SortDirection::from_token(token),
                })
            })
            .collect()
    }

    /// The most allow-listed sorts one request applies.
    pub fn max_sorts(&self) -> usize {
        self.max_sorts
    }

    fn normalize(&self, value: &PhpValue) -> FilterInput {
        match value {
            PhpValue::Str(text) if text.contains(',') => {
                FilterInput::List(self.cap(text.split(',').map(str::to_owned).collect()))
            }
            PhpValue::Str(text) => FilterInput::Single(FilterScalar::Text(self.truncate(text))),
            PhpValue::Array(items) => {
                let flattened = items
                    .iter()
                    .flat_map(|(_, item)| match item {
                        PhpValue::Str(text) => text.split(',').map(str::to_owned).collect(),
                        PhpValue::Array(_) => vec![String::new()],
                    })
                    .collect();
                FilterInput::List(self.cap(flattened))
            }
        }
    }

    fn cap(&self, values: Vec<String>) -> Vec<FilterScalar> {
        values
            .into_iter()
            .take(self.max_filter_values)
            .map(|value| FilterScalar::Text(self.truncate(&value)))
            .collect()
    }

    fn truncate(&self, value: &str) -> String {
        value.chars().take(self.max_value_length).collect()
    }
}

/// The top-level string parameter `name` of a query string.
pub(crate) fn query_parameter(raw_query: &str, name: &str) -> Option<PhpValue> {
    parse_query(raw_query)
        .into_iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(value: &str) -> PhpValue {
        PhpValue::Str(value.to_owned())
    }

    #[test]
    fn reads_nested_keys_as_php_does() {
        let parsed = parse_query("filter[a]=1&filter[b][]=x&filter[b][]=y&filter[a]=2&a.b=3&x[=4&[]=5");
        assert_eq!(
            parsed,
            vec![
                (
                    "filter".to_owned(),
                    PhpValue::Array(vec![
                        ("a".to_owned(), text("2")),
                        (
                            "b".to_owned(),
                            PhpValue::Array(vec![("0".to_owned(), text("x")), ("1".to_owned(), text("y"))])
                        ),
                    ])
                ),
                ("a_b".to_owned(), text("3")),
                ("x_".to_owned(), text("4")),
            ]
        );
    }

    #[test]
    fn a_string_in_the_way_becomes_an_array() {
        let parsed = parse_query("f=1&f[x]=2&f[5]=a&f[]=b&f[x]y=3");
        assert_eq!(
            parsed,
            vec![(
                "f".to_owned(),
                PhpValue::Array(vec![
                    ("x".to_owned(), text("3")),
                    ("5".to_owned(), text("a")),
                    ("6".to_owned(), text("b")),
                ])
            )]
        );
        assert_eq!(
            parse_query("g[a][b=1"),
            vec![("g".to_owned(), PhpValue::Array(vec![("a".to_owned(), text("1"))]))]
        );
    }

    #[test]
    fn reads_intval() {
        assert_eq!(intval(" 12abc"), 12);
        assert_eq!(intval("-3"), -3);
        assert_eq!(intval("abc"), 0);
        assert_eq!(intval("99999999999999999999"), i64::MAX);
        assert_eq!(intval("-99999999999999999999"), i64::MIN);
        // PHP >= 7.1 reads a leading float and an exponent.
        for (text, expected) in [
            ("1e2", 100),
            ("1.5e3", 1500),
            ("12.7", 12),
            ("-1e2", -100),
            (".5", 0),
            ("5.", 5),
            ("1e", 1),
            ("1e+2", 100),
            ("1E2", 100),
            (" 1e2x", 100),
            ("1e-2", 0),
            ("9.9e18", i64::MAX),
            ("1e999", 0),
            ("-1e999", 0),
            ("0x1A", 0),
            ("+", 0),
            ("-.", 0),
        ] {
            assert_eq!(intval(text), expected, "{text}");
        }
        assert_eq!(PhpValue::Array(vec![]).intval(), 0);
        assert_eq!(integer_key("-0"), None);
        assert_eq!(integer_key("-4"), Some(-4));
    }
}
