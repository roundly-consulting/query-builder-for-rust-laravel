//! The shared, bounded query-string reader other crates parse whole query strings with.

#![allow(missing_docs)]

use query_builder_for_rust_laravel::query_string;
use serde_json::json;

fn on_worker_stack<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(work)
        .unwrap_or_else(|error| panic!("{error}"))
        .join()
        .unwrap_or_else(|_| panic!("the parse panicked"))
}

#[test]
fn reads_the_query_as_php_does_with_lists_as_arrays() {
    let parsed = query_string::parse("a=1&tags[]=x&tags[]=y&filter[status]=open&filter[ids][0]=3&a.b=4&gap[1]=z");
    assert_eq!(
        serde_json::Value::Object(parsed),
        json!({
            "a": "1",
            "tags": ["x", "y"],
            "filter": {"status": "open", "ids": ["3"]},
            "a_b": "4",
            "gap": {"1": "z"},
        })
    );
}

#[test]
fn a_hundred_thousand_brackets_neither_overflow_nor_survive() {
    let parsed = on_worker_stack(|| query_string::parse(&format!("a{}=1&b=2", "[".repeat(100_000))));
    assert_eq!(parsed.get("b"), Some(&json!("2")));

    let parsed = on_worker_stack(|| query_string::parse(&format!("a{}=1&b=2", "[x]".repeat(100_000))));
    assert_eq!(serde_json::Value::Object(parsed), json!({"b": "2"}));
}

#[test]
fn keeps_sixty_four_levels_and_drops_deeper_keys() {
    let kept = query_string::parse(&format!("a{}=1", "[k]".repeat(64)));
    assert!(kept.contains_key("a"));
    let dropped = query_string::parse(&format!("a=1&a{}=1", "[k]".repeat(65)));
    assert!(dropped.is_empty());
}

#[test]
fn reads_at_most_a_thousand_parameters() {
    let mut raw: String = (0..1000)
        .map(|index| format!("p{index}=1&"))
        .collect::<Vec<_>>()
        .concat();
    raw.push_str("late=1");
    let parsed = query_string::parse(&raw);
    assert_eq!(parsed.len(), 1000);
    assert!(!parsed.contains_key("late"));
}
