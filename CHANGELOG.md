# Changelog

All notable changes to `query-builder-for-rust-laravel` are documented in this file. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/).

## 0.2.0 - 2026-12-17

### Changed

- Builds on Laravel Rust 0.4 (`laravel-rust = "0.4"`, `laravel-rust-database = "0.4"`), with
  `package-toolkit-for-rust-laravel` 0.2 and `enums-for-rust-laravel` 0.2. `FilterValue` and the page-size
  rule read 0.4's opaque `InputValue`. No API or wire change.

## 0.1.0 - 2026-12-16

### Changed

- Builds on Laravel Rust 0.3 (`laravel-rust = "0.3"`); test migrations take 0.3's `Transaction`.

### Added

- The enums' `Helpers` (`label()`, `to_options()`) re-exported at the crate root.
- The query builder: allow-listed filters and sorts read from the query string, applied to a Laravel
  Rust query, with the PHP and Node twins' wire (`filter[name]=operator:value`, `sort=-a,b`) and
  their shared contract fixtures.
- Filters: exact, partial, begins/ends with, search across columns, fixed operator, client-chosen
  operators with value shapes (`text`, `uuid`, `id`, `boolean`), boolean, nullable with a sentinel,
  relation, JSON array membership, trashed, scope, callback and custom.
- `400` errors for unknown filters and sorts (or `ignore` mode), translated in en and sk, with the
  reflected keys bounded.
- `query_string::parse`: a whole query string as PHP reads it, as JSON, bounded at 1000
  parameters and 64 nesting levels, for crates that validate query input themselves.
- Request limits (`max_filter_values`, `max_value_length`, `max_sorts`), page sizes
  (`page_size::rules`, `resolve`, `from_request`) and the `FilterValue` validation rule.

### Fixed

- The README registers the provider inside `main`, so the example compiles and runs.
- A `NotEqual` operator filter with a shape excludes nothing for a value of another shape, as every other negation does, instead of matching nothing.
- `AllowedFilter::trashed()` is model-only and filters the qualified `<table>.deleted_at`, so a join with another soft-deleting table is no longer ambiguous; `trashed_on(column)` serves `db::table` queries.
- The page size reads a leading float or exponent as PHP's `intval()` does (`per_page=1e2` is 100).
- A `[]` append past the largest integer key (`filter[9223372036854775807]=a&filter[]=b`) is dropped as PHP drops it, instead of overflowing.
- The README install line drops `--features`: the host's own driver feature completes the build.
- A query string nested deeper than 64 levels no longer overflows the stack: the reader drops the
  parameter as PHP's `max_input_nesting_level` does, and reads at most 1000 parameters
  (`max_input_vars`).
- PostgreSQL: the new `Number`, `Date` and `Timestamp` value shapes bind typed values, so operator
  and exact filters on numeric, date and timestamp columns no longer fail with a `500`.
- A declared trashed filter hides trashed rows by default, as PHP's `SoftDeletingScope` does.
- `page_size::rules` requires an integer, as PHP's `integer` rule does.
- A search filter caps its phrase with the builder's own settings (`with_config`).
- LIKE filters bind their escape character, so MySQL's `NO_BACKSLASH_ESCAPES` mode can't turn `%`
  and `_` back into wildcards.
- Error messages name `as_text`, not PHP's `asText`.
