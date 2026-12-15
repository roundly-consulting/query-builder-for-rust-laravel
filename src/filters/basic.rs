use laravel::db::{Builder, col};

use super::{Filter, compare, exact, not_equal, not_partial, nothing, partial};
use crate::data::{FilterInput, FilterScalar};
use crate::enums::{FilterOperator, FilterValueShape};

/// Equality: `= value`, or `in (…)` for a list. An empty element is no value, and a filter left
/// with none adds no constraint.
///
/// Values bind as text unless the filter is [`shaped`](Self::shaped): PostgreSQL compares a typed
/// parameter strictly, so a `bigint`, `uuid` or `boolean` column needs its shape (a value that
/// doesn't fit it then matches nothing).
#[derive(Clone, Copy, Debug, Default)]
pub struct ExactFilter {
    shape: Option<FilterValueShape>,
}

impl ExactFilter {
    /// Equality on a text column.
    pub const fn new() -> Self {
        Self { shape: None }
    }

    /// Equality on a column holding `shape`.
    pub const fn shaped(shape: FilterValueShape) -> Self {
        Self { shape: Some(shape) }
    }
}

impl<M> Filter<M> for ExactFilter {
    fn apply(&self, query: Builder<M>, value: &FilterInput, property: &str) -> Builder<M> {
        match value.shaped_values(self.shape) {
            Some(values) => query.filter(exact(property, values, value.is_list())),
            None => query.filter(nothing()),
        }
    }
}

/// `!=` with the multi-value reading a negation needs: "none of these", and a NULL column matches
/// (a person filtering for "not draft" expects the rows with no status too).
#[derive(Clone, Copy, Debug, Default)]
pub struct NotEqualFilter;

impl<M> Filter<M> for NotEqualFilter {
    fn apply(&self, query: Builder<M>, value: &FilterInput, property: &str) -> Builder<M> {
        query.filter(not_equal(property, value.present_values()))
    }
}

/// A fixed comparison chosen in code. A list is an OR of the comparison, except `!=`, whose list
/// reads "none of these" (plain SQL: a NULL column matches neither form). As with
/// [`ExactFilter`], a column that isn't text needs its shape.
#[derive(Clone, Copy, Debug)]
pub struct OperatorFilter {
    operator: FilterOperator,
    shape: Option<FilterValueShape>,
}

impl OperatorFilter {
    /// A filter comparing a text column with `operator`.
    pub const fn new(operator: FilterOperator) -> Self {
        Self { operator, shape: None }
    }

    /// The same comparison on a column holding `shape`.
    #[must_use]
    pub const fn shaped(mut self, shape: FilterValueShape) -> Self {
        self.shape = Some(shape);
        self
    }
}

impl<M> Filter<M> for OperatorFilter {
    fn apply(&self, query: Builder<M>, value: &FilterInput, property: &str) -> Builder<M> {
        match value.shaped_values(self.shape) {
            Some(values) => query.filter(compare(property, self.operator, values, value.is_list())),
            // A value of another shape matches nothing, so its negation excludes nothing (as every
            // other negation here does).
            None if self.operator == FilterOperator::NotEqual => query,
            None => query.filter(nothing()),
        }
    }
}

/// A LIKE match with `%`, `_` and `\` escaped, `ilike` on PostgreSQL. A list is an OR; an empty
/// element is no value. Both wildcards on is "contains"; anchoring one side is begins/ends with.
#[derive(Clone, Copy, Debug)]
pub struct PartialFilter {
    leading_wildcard: bool,
    trailing_wildcard: bool,
}

impl PartialFilter {
    /// `%value%`.
    pub const fn contains() -> Self {
        Self::new(true, true)
    }

    /// A match with the given wildcards: `leading` prepends `%`, `trailing` appends it.
    pub const fn new(leading_wildcard: bool, trailing_wildcard: bool) -> Self {
        Self {
            leading_wildcard,
            trailing_wildcard,
        }
    }
}

impl Default for PartialFilter {
    fn default() -> Self {
        Self::contains()
    }
}

impl<M> Filter<M> for PartialFilter {
    fn apply(&self, query: Builder<M>, value: &FilterInput, property: &str) -> Builder<M> {
        query.filter(partial(
            property,
            &present_texts(value),
            self.leading_wildcard,
            self.trailing_wildcard,
        ))
    }
}

/// The negation of [`PartialFilter`]: contains none of the values, and a NULL column matches. An
/// empty needle is no value, never `not like '%%'`.
#[derive(Clone, Copy, Debug, Default)]
pub struct NotPartialFilter;

impl<M> Filter<M> for NotPartialFilter {
    fn apply(&self, query: Builder<M>, value: &FilterInput, property: &str) -> Builder<M> {
        query.filter(not_partial(property, &present_texts(value)))
    }
}

/// The soft-delete toggle, on the `deleted_at` column (the property): `with` includes trashed
/// rows, `only` keeps only them, anything else keeps the rows that aren't trashed.
///
/// Laravel Rust has no soft-delete global scope, so the filter states the default itself: a
/// [`QueryBuilder`](crate::QueryBuilder) that declares it applies it to every request, named or
/// not, as PHP's kept `SoftDeletingScope` does.
#[derive(Clone, Copy, Debug, Default)]
pub struct TrashedFilter;

impl<M> Filter<M> for TrashedFilter {
    fn apply(&self, query: Builder<M>, value: &FilterInput, property: &str) -> Builder<M> {
        match value.as_text() {
            Some("with") => query,
            Some("only") => query.filter(col(property).is_not_null()),
            _ => query.filter(col(property).is_null()),
        }
    }
}

/// The non-empty elements as text, as PHP's `(string)` cast gives them.
fn present_texts(value: &FilterInput) -> Vec<String> {
    value
        .items()
        .iter()
        .filter(|scalar| !scalar.is_empty())
        .map(FilterScalar::php_string)
        .collect()
}
