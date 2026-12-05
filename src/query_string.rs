//! A whole query string as PHP's `parse_str` (and so Laravel's `$request->query()`) reads it,
//! for crates that validate query input themselves.
//!
//! Bounded as PHP bounds `$_GET`: at most 1000 parameters are read, and a key nested deeper than
//! 64 levels (`max_input_nesting_level`) removes its top-level parameter. Neither the parse nor
//! the value tree recurses past that depth, so no query string can overflow a worker's stack.

use serde_json::{Map, Value};

use crate::request::{PhpValue, parse_query};

/// The parameters of a raw (still percent-encoded) query string, as JSON: a PHP array whose keys
/// are `0..n` in order is a JSON array, any other array an object, and every leaf a string.
pub fn parse(raw: &str) -> Map<String, Value> {
    parse_query(raw)
        .into_iter()
        .map(|(key, value)| (key, json(value)))
        .collect()
}

fn json(value: PhpValue) -> Value {
    match value {
        PhpValue::Str(text) => Value::String(text),
        PhpValue::Array(items) => {
            let list = items
                .iter()
                .enumerate()
                .all(|(index, (key, _))| *key == index.to_string());
            if list && !items.is_empty() {
                Value::Array(items.into_iter().map(|(_, value)| json(value)).collect())
            } else {
                Value::Object(items.into_iter().map(|(key, value)| (key, json(value))).collect())
            }
        }
    }
}
