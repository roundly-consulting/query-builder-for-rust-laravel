//! The page size of a list endpoint: `per_page`, validated against the configured cap and
//! resolved with a default (the PHP twin's `HasPageSize` request trait).

use laravel::http::Request;
use laravel::validation::{Rule, Rules};

use crate::config::QueryBuilderConfig;
use crate::request::query_parameter;

/// Add the page-size rules to a request's rules: the configured `per_page` field is nullable,
/// at least 1 and at most `pagination.max_per_page`, so a larger page answers `422`.
///
/// ```ignore
/// impl ValidatesRequest for ListPosts {
///     async fn rules(&self, _request: &Request, rules: Rules) -> laravel::Result<Rules> {
///         Ok(page_size::rules(rules))
///     }
/// }
/// ```
pub fn rules(rules: Rules) -> Rules {
    let config = QueryBuilderConfig::current();
    let name = config.per_page_name().to_owned();
    let max = i64::try_from(config.max_per_page).unwrap_or(i64::MAX);
    rules
        .nullable(name.clone())
        .field(name, [Rule::min_value(1), Rule::max_value(max)])
}

/// The page size for a requested value: the value capped at the maximum (defence in depth), or
/// the default when it is absent or below 1.
pub fn resolve(requested: Option<i64>) -> u64 {
    let config = QueryBuilderConfig::current();
    match requested.and_then(|value| u64::try_from(value).ok()) {
        Some(value) if value >= 1 => value.min(config.max_per_page),
        _ => config.default_per_page(),
    }
}

/// The page size the request asks for in the configured `per_page` parameter, read as PHP's
/// `$request->integer()` reads it, then [`resolve`]d.
pub fn from_request(request: &Request) -> u64 {
    from_query_string(request.uri().query().unwrap_or_default())
}

/// The page size a raw query string asks for.
pub fn from_query_string(raw_query: &str) -> u64 {
    let config = QueryBuilderConfig::current();
    resolve(query_parameter(raw_query, config.per_page_name()).map(|value| value.intval()))
}

/// The configured paginator page parameter: chain it onto a paginator,
/// `query.paginate(n).page_name(page_size::page_name())`.
pub fn page_name() -> String {
    QueryBuilderConfig::current().page_name().to_owned()
}
