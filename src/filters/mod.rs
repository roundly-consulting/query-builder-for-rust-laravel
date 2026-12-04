//! The filter strategies an [`AllowedFilter`](crate::AllowedFilter) applies, and the [`Filter`]
//! trait a host implements for its own.
//!
//! Every strategy binds its values and builds its SQL through the query builder: no request text
//! ever reaches an operator or identifier position.

use std::sync::Arc;

use laravel::db::{self, Builder, Condition, Expr, Value, col};

use crate::data::FilterInput;
use crate::enums::FilterOperator;

mod basic;
mod equality;
mod requested;
mod search;

pub use basic::{ExactFilter, NotEqualFilter, NotPartialFilter, OperatorFilter, PartialFilter, TrashedFilter};
pub use equality::{FILTER_SENTINEL_NONE, JsonContainsOperatorFilter, NullableOperatorFilter, RelationOperatorFilter};
pub use requested::RequestedOperatorFilter;
pub use search::SearchFilter;

/// A filter: adds its constraint for a normalised request value.
pub trait Filter<M>: Send + Sync {
    /// Apply the filter for `value` to `query`. `property` is the filter's internal name (the
    /// column, scope or relation it works on).
    fn apply(&self, query: Builder<M>, value: &FilterInput, property: &str) -> Builder<M>;
}

impl<M, F: Filter<M> + ?Sized> Filter<M> for Arc<F> {
    fn apply(&self, query: Builder<M>, value: &FilterInput, property: &str) -> Builder<M> {
        (**self).apply(query, value, property)
    }
}

/// A filter that runs a function: `(query, value, property) -> query`.
pub struct CallbackFilter<M> {
    callback: Callback<M>,
}

type Callback<M> = Arc<dyn Fn(Builder<M>, &FilterInput, &str) -> Builder<M> + Send + Sync>;

impl<M> CallbackFilter<M> {
    /// A filter running `callback`.
    pub fn new(callback: impl Fn(Builder<M>, &FilterInput, &str) -> Builder<M> + Send + Sync + 'static) -> Self {
        Self {
            callback: Arc::new(callback),
        }
    }
}

impl<M> Filter<M> for CallbackFilter<M> {
    fn apply(&self, query: Builder<M>, value: &FilterInput, property: &str) -> Builder<M> {
        (self.callback)(query, value, property)
    }
}

/// A filter that narrows the query by a scope: a function from the value to a condition, as
/// Laravel Rust scopes are written (`Post::by_author`).
pub struct ScopeFilter {
    scope: Arc<dyn Fn(&FilterInput) -> Condition + Send + Sync>,
}

impl ScopeFilter {
    /// A filter narrowing by `scope`.
    pub fn new(scope: impl Fn(&FilterInput) -> Condition + Send + Sync + 'static) -> Self {
        Self { scope: Arc::new(scope) }
    }
}

impl<M> Filter<M> for ScopeFilter {
    fn apply(&self, query: Builder<M>, value: &FilterInput, _property: &str) -> Builder<M> {
        query.filter((self.scope)(value))
    }
}

/// A condition no row meets: matching nothing has to be said, because dropping the filter would
/// show the unfiltered list.
pub(crate) fn nothing() -> Condition {
    db::any(Vec::<Condition>::new())
}

/// The text of a bound value, as PHP's `(string)` cast gives it.
pub(crate) fn value_text(value: &Value<'static>) -> String {
    match value {
        Value::Text(Some(text)) => text.to_string(),
        Value::Boolean(Some(true)) => "1".to_owned(),
        Value::BigInteger(Some(int)) => int.to_string(),
        Value::Uuid(Some(uuid)) => uuid.to_string(),
        _ => String::new(),
    }
}

/// `property = value`, or `property in (…)` for a list; `None` for no value.
pub(crate) fn exact(property: &str, values: Vec<Value<'static>>, list: bool) -> Option<Condition> {
    match (values.len(), list) {
        (0, _) => None,
        (_, true) => Some(col(property).is_in(values)),
        (_, false) => values.into_iter().next().map(|value| col(property).eq(value)),
    }
}

/// `property <op> value`; a list is an OR of the comparison, except `!=`, which is "none of these".
pub(crate) fn compare(
    property: &str,
    operator: FilterOperator,
    values: Vec<Value<'static>>,
    list: bool,
) -> Option<Condition> {
    if values.is_empty() {
        return None;
    }
    if list && operator == FilterOperator::NotEqual {
        return Some(col(property).is_not_in(values));
    }
    let one = |value: Value<'static>| {
        let column = col(property);
        match operator {
            FilterOperator::Equal => column.eq(value),
            FilterOperator::NotEqual => column.ne(value),
            FilterOperator::GreaterThan => column.gt(value),
            FilterOperator::GreaterThanOrEqual => column.ge(value),
            FilterOperator::LessThan => column.lt(value),
            FilterOperator::LessThanOrEqual => column.le(value),
        }
    };
    if list {
        Some(db::any(values.into_iter().map(one).collect::<Vec<_>>()))
    } else {
        values.into_iter().next().map(one)
    }
}

/// "None of these, or no value at all".
pub(crate) fn not_equal(property: &str, values: Vec<Value<'static>>) -> Option<Condition> {
    (!values.is_empty()).then(|| col(property).is_not_in(values) | col(property).is_null())
}

/// An OR of escaped LIKE matches, one per non-empty text.
pub(crate) fn partial(property: &str, texts: &[String], leading: bool, trailing: bool) -> Option<Condition> {
    let prefix = if leading { "%" } else { "" };
    let suffix = if trailing { "%" } else { "" };
    let conditions: Vec<Condition> = texts
        .iter()
        .map(|text| like_literal(col(property), prefix, text, suffix))
        .collect();
    (!conditions.is_empty()).then(|| db::any(conditions))
}

/// "Contains none of these": an AND of negated matches, each also matching NULL.
pub(crate) fn not_partial(property: &str, texts: &[String]) -> Option<Condition> {
    let conditions: Vec<Condition> = texts
        .iter()
        .map(|text| !like_literal(col(property), "%", text, "%") | col(property).is_null())
        .collect();
    (!conditions.is_empty()).then(|| db::all(conditions))
}

/// A case-insensitive LIKE of `prefix`, `text` and `suffix` where `%`, `_` and `\` in `text` match
/// only themselves.
///
/// The escape character is bound (`like ? escape ?`), as the PHP twin does: MySQL with
/// `NO_BACKSLASH_ESCAPES` has no default escape character, and a literal `'\'` would read
/// differently in each `sql_mode`.
pub(crate) fn like_literal(expr: Expr, prefix: &str, text: &str, suffix: &str) -> Condition {
    let mut pattern = String::with_capacity(prefix.len() + text.len() + suffix.len());
    pattern.push_str(prefix);
    for character in text.chars() {
        if matches!(character, '\\' | '%' | '_') {
            pattern.push('\\');
        }
        pattern.push(character);
    }
    pattern.push_str(suffix);
    let escape = "\\";
    expr.like(db::raw!("{pattern} escape {escape}"))
}
