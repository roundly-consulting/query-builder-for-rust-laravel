//! # Query Builder for Rust Laravel
//!
//! Allow-listed filtering and sorting from the query string, speaking the same wire as the PHP
//! and Node twins:
//!
//! ```text
//! ?filter[status]=not:draft,archived&filter[views]=gte:100&filter[owner]=none&sort=-created_at,title
//! ```
//!
//! Declare what a request may use, then build the query:
//!
//! ```ignore
//! use query_builder_for_rust_laravel::{AllowedFilter, FilterValueShape, QueryBuilder, RequestedOperator};
//!
//! let posts = QueryBuilder::new(Post::query(), &request)
//!     .allowed_filters([
//!         AllowedFilter::operators("status", [RequestedOperator::Not]),
//!         AllowedFilter::operators("views", [RequestedOperator::GreaterThanOrEqual]).shape(FilterValueShape::Id),
//!         AllowedFilter::nullable("owner").internal_name("owner_id").shape(FilterValueShape::Id),
//!     ])
//!     .allowed_sorts(["created_at", "title"])
//!     .default_sort("-created_at")
//!     .build()?
//!     .get()
//!     .await?;
//! ```
//!
//! An un-allow-listed key answers `400` with the translated message (or is dropped in `ignore`
//! mode). A client's operator is honoured only when the filter declared it, a value of the wrong
//! shape matches nothing instead of reaching the driver, and request-driven work is bounded.
//!
//! This crate is a builder: there is no manager or helper to resolve. Register
//! [`QueryBuilderServiceProvider`] for the settings and the translated messages:
//!
//! ```ignore
//! Application::configure().with_providers(|providers| {
//!     providers.add(query_builder_for_rust_laravel::QueryBuilderServiceProvider);
//! });
//! ```

mod allowed_filter;
mod builder;
mod config;
pub mod data;
mod enums;
mod error;
pub mod filters;
pub mod key_list;
pub mod page_size;
mod provider;
pub mod query_string;
mod request;
mod rules;
mod sorts;

pub use allowed_filter::AllowedFilter;
pub use builder::QueryBuilder;
pub use config::QueryBuilderConfig;
pub use data::{FilterInput, FilterScalar, RequestedFilterValue, RequestedFilterValues, SortParameter};
pub use enums::{
    FilterOperator, FilterValueShape, RequestedOperator, ShapedValue, SortDirection, UnknownParameterMode,
};
/// The enum helpers (`label()`, `to_options()`) of [`FilterOperator`], [`SortDirection`] and the other enums.
pub use enums_for_rust_laravel::Helpers;
pub use error::{InvalidFilterDeclaration, QueryBuilderError};
pub use filters::{FILTER_SENTINEL_NONE, Filter};
pub use provider::QueryBuilderServiceProvider;
pub use request::QueryBuilderRequest;
pub use rules::FilterValue;
pub use sorts::{AllowedSort, FieldSort, Sort};

/// The translation namespace: `query-builder::errors.unknown_filter`.
pub const NAMESPACE: &str = "query-builder";
