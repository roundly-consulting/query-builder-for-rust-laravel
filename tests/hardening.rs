//! Request-driven work stays bounded: nesting, parameter counts and the search cap (dual-review
//! findings A1, A3 and A4).

#![allow(missing_docs)]

use std::time::{Duration, Instant};

use query_builder_for_rust_laravel::{FilterInput, QueryBuilderConfig, QueryBuilderRequest, page_size};

/// Run `work` on a thread with a Tokio worker's 2 MiB stack.
fn on_worker_stack<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(work)
        .unwrap_or_else(|error| panic!("{error}"))
        .join()
        .unwrap_or_else(|_| panic!("the parse panicked"))
}

#[test]
fn a_deeply_nested_key_is_dropped_as_php_drops_it() {
    let keys = on_worker_stack(|| {
        let raw = format!("filter{}=1&filter[ok]=2", "[]".repeat(32_000));
        QueryBuilderRequest::parse_with(&raw, &QueryBuilderConfig::default()).filter_keys()
    });
    assert_eq!(keys, ["ok"]);

    let size = on_worker_stack(|| page_size::from_query_string(&format!("x{}=1&per_page=5", "[a]".repeat(20_000))));
    assert_eq!(size, 5);
}

#[test]
fn nesting_stops_at_php_s_sixty_four_levels() {
    let config = QueryBuilderConfig::default();
    // `filter[a]` plus 63 more levels is 64 segments: kept.
    let kept = QueryBuilderRequest::parse_with(&format!("filter[a]{}=1", "[]".repeat(63)), &config);
    assert_eq!(kept.filter_keys(), ["a"]);
    // One more drops the whole top-level parameter, as PHP's `max_input_nesting_level` does.
    let dropped = QueryBuilderRequest::parse_with(&format!("filter[b]=1&filter[a]{}=1", "[]".repeat(64)), &config);
    assert_eq!(dropped.filter_keys(), Vec::<String>::new());
}

#[test]
fn parsing_reads_at_most_php_s_thousand_parameters() {
    let raw = "filter[]=&".repeat(40_000);
    let started = Instant::now();
    let request = QueryBuilderRequest::parse_with(&raw, &QueryBuilderConfig::default());
    assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
    assert_eq!(request.filter_keys().len(), 1000);

    // The 1001st parameter is never read.
    let raw = format!("{}filter[late]=1", "a=1&".repeat(1000));
    let request = QueryBuilderRequest::parse_with(&raw, &QueryBuilderConfig::default());
    assert_eq!(request.filter("late"), None::<FilterInput>);
}

#[test]
fn an_append_past_the_largest_integer_key_is_dropped_as_php_drops_it() {
    let request = QueryBuilderRequest::parse_with(
        "filter[9223372036854775807]=a&filter[]=b",
        &QueryBuilderConfig::default(),
    );
    assert_eq!(request.filter_keys(), ["9223372036854775807"]);
    assert_eq!(
        page_size::from_query_string("x[9223372036854775807]=1&x[]=2&per_page=5"),
        5
    );
}
