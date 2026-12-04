# Changelog

All notable changes to `query-builder-for-rust-laravel` are documented in this file. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/).

## Unreleased

### Added

- The query builder: allow-listed filters and sorts read from the query string, applied to a Laravel
  Rust query, with the PHP and Node twins' wire (`filter[name]=operator:value`, `sort=-a,b`) and
  their shared contract fixtures.
- Filters: exact, partial, begins/ends with, search across columns, fixed operator, client-chosen
  operators with value shapes (`text`, `uuid`, `id`, `boolean`), boolean, nullable with a sentinel,
  relation, JSON array membership, trashed, scope, callback and custom.
- `400` errors for unknown filters and sorts (or `ignore` mode), translated in en and sk, with the
  reflected keys bounded.
- Request limits (`max_filter_values`, `max_value_length`, `max_sorts`), page sizes
  (`page_size::rules`, `resolve`, `from_request`) and the `FilterValue` validation rule.

