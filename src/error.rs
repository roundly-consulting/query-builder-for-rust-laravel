//! The crate's errors. The 400s are the PHP twin's translated messages; the declaration errors
//! are developer-facing English, as in PHP.

use package_toolkit_for_rust_laravel::translation;

use crate::enums::RequestedOperator;
use crate::key_list;

/// Everything that can go wrong building a query from a request.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, laravel::errors::Status)]
pub enum QueryBuilderError {
    /// The request names a filter the endpoint didn't allow (`mode.unknown_filter = reject`).
    #[error("{}", unknown_message("unknown_filter", unknown, allowed))]
    #[status(400)]
    UnknownFilter {
        /// The un-allow-listed keys, in request order.
        unknown: Vec<String>,
        /// The allowed filter names, in declaration order.
        allowed: Vec<String>,
    },

    /// The request names a sort the endpoint didn't allow (`mode.unknown_sort = reject`).
    #[error("{}", unknown_message("unknown_sort", unknown, allowed))]
    #[status(400)]
    UnknownSort {
        /// The un-allow-listed keys, in request order.
        unknown: Vec<String>,
        /// The allowed sort names, in declaration order.
        allowed: Vec<String>,
    },

    /// A filter was declared with an operator it can't perform.
    #[error(
        "{filter} cannot perform the `{operator}` operator; it supports {}.",
        join(supported)
    )]
    #[status(500)]
    UnsupportedOperator {
        /// The operator.
        operator: RequestedOperator,
        /// The operators the filter supports.
        supported: Vec<RequestedOperator>,
        /// The filter, as the message names it.
        filter: String,
    },

    /// A filter was declared with arguments it can't work with.
    #[error(transparent)]
    #[status(500)]
    InvalidFilterDeclaration(#[from] InvalidFilterDeclaration),
}

/// Why a filter declaration is invalid.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InvalidFilterDeclaration {
    /// A search filter names no column.
    #[error("A search filter needs at least one column to search.")]
    NoColumns,

    /// A search column is not a bare or table-qualified name.
    #[error(
        "A search filter cannot search `{0}`: a column is a bare or table-qualified name (`name`, `users.name`). Declare a column that has to be compared as text in `as_text` rather than casting it here."
    )]
    NotAColumn(String),

    /// An `as_text` column isn't searched.
    #[error("A search filter lists `{column}` in `as_text`, but does not search it; its columns are {}.", columns.join(", "))]
    AsTextNotSearched {
        /// The `as_text` column.
        column: String,
        /// The searched columns.
        columns: Vec<String>,
    },

    /// A modifier was used on a filter kind that doesn't take it.
    #[error("The `{filter}` filter is {kind}, which takes no `{modifier}()`.")]
    UnsupportedModifier {
        /// The filter's public name.
        filter: String,
        /// The filter's kind, such as `an exact filter`.
        kind: &'static str,
        /// The modifier.
        modifier: &'static str,
    },
}

fn unknown_message(key: &str, unknown: &[String], allowed: &[String]) -> String {
    translation::trans_with(
        &format!("query-builder::errors.{key}"),
        &[
            ("unknown", &key_list::summarize(unknown, 5, 64)),
            ("allowed", &allowed.join(", ")),
        ],
    )
}

fn join(operators: &[RequestedOperator]) -> String {
    operators
        .iter()
        .map(|operator| operator.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}
