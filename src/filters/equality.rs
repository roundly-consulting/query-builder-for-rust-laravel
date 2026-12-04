//! The filters that answer exactly two questions, "is one of these" and "is none of these":
//! a nullable column, a relation and a JSON array.

use std::marker::PhantomData;

use laravel::db::{self, Builder, Condition, Value, col};
use laravel::model::{Model, Relation};

use super::{Filter, nothing};
use crate::data::{FilterInput, RequestedFilterValues};
use crate::enums::{FilterValueShape, RequestedOperator};
use crate::error::QueryBuilderError;

/// The sentinel value that means "unset" on the wire.
pub const FILTER_SENTINEL_NONE: &str = "none";

/// `is` plus the declared operators, refusing any but `is` and `not`.
fn equality_operators(
    operators: impl IntoIterator<Item = RequestedOperator>,
    filter: &str,
) -> Result<Vec<RequestedOperator>, QueryBuilderError> {
    let mut allowed = vec![RequestedOperator::Is];
    for operator in operators {
        if operator != RequestedOperator::Is && operator != RequestedOperator::Not {
            return Err(QueryBuilderError::UnsupportedOperator {
                operator,
                supported: vec![RequestedOperator::Is, RequestedOperator::Not],
                filter: filter.to_owned(),
            });
        }
        if !allowed.contains(&operator) {
            allowed.push(operator);
        }
    }
    Ok(allowed)
}

/// Exact match on a nullable column, with a sentinel for "unset" and a client-chosen negation.
///
/// `filter[project]=none` matches the rows with no project, `not:none` the rows with one, and a
/// negation of a real value also matches the unset rows. Values are shape-checked: when every
/// named value has the wrong shape the filter matches nothing rather than dropping itself.
#[derive(Clone, Debug)]
pub struct NullableOperatorFilter {
    shape: FilterValueShape,
    allowed: Vec<RequestedOperator>,
    sentinel: String,
}

impl NullableOperatorFilter {
    /// A filter accepting `operators` beyond the implicit `is`.
    ///
    /// # Errors
    ///
    /// [`QueryBuilderError::UnsupportedOperator`] for any operator but `is` and `not`.
    pub fn new(
        shape: FilterValueShape,
        operators: impl IntoIterator<Item = RequestedOperator>,
        sentinel: impl Into<String>,
    ) -> Result<Self, QueryBuilderError> {
        Ok(Self {
            shape,
            allowed: equality_operators(operators, "NullableOperatorFilter")?,
            sentinel: sentinel.into(),
        })
    }

    fn condition(&self, value: &FilterInput, property: &str) -> Option<Condition> {
        let parsed = RequestedFilterValues::parse(value, &self.allowed);
        let unset = parsed.contains(&self.sentinel);
        let named = parsed.without(&self.sentinel);
        let usable = RequestedFilterValues::bindable(&named, self.shape);
        let column = || col(property);

        if named.is_empty() && !unset {
            return None;
        }
        if parsed.negated() {
            return Some(if unset {
                column().is_not_null() & column().is_not_in(usable)
            } else {
                column().is_not_in(usable) | column().is_null()
            });
        }
        if !named.is_empty() && usable.is_empty() {
            return Some(if unset { column().is_null() } else { nothing() });
        }

        Some(if usable.is_empty() {
            column().is_null()
        } else if unset {
            column().is_in(usable) | column().is_null()
        } else {
            column().is_in(usable)
        })
    }
}

impl<M> Filter<M> for NullableOperatorFilter {
    fn apply(&self, query: Builder<M>, value: &FilterInput, property: &str) -> Builder<M> {
        query.filter(self.condition(value, property))
    }
}

/// Match on a relation: "has a related row with one of these", and for a negation "has no
/// related row with any of these" (never a negated `has`, which keeps a row that has another
/// related row).
///
/// `column` is the column inside the relation, qualified (`labels.id`). With a sentinel,
/// `filter[label]=none` is the rows related to nothing and `not:none` the rows related to
/// something.
pub struct RelationOperatorFilter<M, R> {
    relation: R,
    column: String,
    shape: FilterValueShape,
    allowed: Vec<RequestedOperator>,
    sentinel: Option<String>,
    model: PhantomData<fn() -> M>,
}

impl<M: Model, R: Relation<M>> RelationOperatorFilter<M, R> {
    /// A filter on `relation`, matching `column` inside it.
    ///
    /// # Errors
    ///
    /// [`QueryBuilderError::UnsupportedOperator`] for any operator but `is` and `not`.
    pub fn new(
        relation: R,
        column: impl Into<String>,
        shape: FilterValueShape,
        operators: impl IntoIterator<Item = RequestedOperator>,
        sentinel: Option<String>,
    ) -> Result<Self, QueryBuilderError> {
        Ok(Self {
            relation,
            column: column.into(),
            shape,
            allowed: equality_operators(operators, "RelationOperatorFilter")?,
            sentinel,
            model: PhantomData,
        })
    }

    /// The condition for `value`.
    ///
    /// # Panics
    ///
    /// Panics when the relation isn't a relation method `#[model]` generated (the framework's
    /// rule for every relation condition).
    fn condition(&self, value: &FilterInput) -> Option<Condition> {
        let parsed = RequestedFilterValues::parse(value, &self.allowed);
        if parsed.values.is_empty() {
            return None;
        }
        let empty = self
            .sentinel
            .as_deref()
            .is_some_and(|sentinel| parsed.contains(sentinel));
        let named = match &self.sentinel {
            Some(sentinel) => parsed.without(sentinel),
            None => parsed.values.clone(),
        };
        let usable = RequestedFilterValues::bindable(&named, self.shape);
        let matches = |usable: Vec<Value<'static>>| self.relation.exists_where(col(&self.column).is_in(usable));

        if empty {
            return Some(match (parsed.negated(), usable.is_empty()) {
                (true, true) => self.relation.exists(),
                (true, false) => self.relation.exists() & !matches(usable),
                (false, true) => !self.relation.exists(),
                (false, false) => !self.relation.exists() | matches(usable),
            });
        }
        if usable.is_empty() {
            // No row can be related to a value the key column can't hold.
            return (!parsed.negated()).then(nothing);
        }

        Some(if parsed.negated() {
            !matches(usable)
        } else {
            matches(usable)
        })
    }
}

impl<M: Model, R: Relation<M>> Filter<M> for RelationOperatorFilter<M, R> {
    fn apply(&self, query: Builder<M>, value: &FilterInput, _property: &str) -> Builder<M> {
        query.filter(self.condition(value))
    }
}

/// Membership in a JSON array column (`tags`): several values are OR-ed ("tagged any of these"),
/// their negation AND-ed ("none of these"), and a NULL column matches a negation.
///
/// JSON membership is type-strict, so the elements' shape decides the binding: `Id` binds
/// integers, `Boolean` booleans, `Number` integers or floats, and `Text`, `Uuid`, `Date` and
/// `Timestamp` text (JSON stores them as strings).
#[derive(Clone, Debug)]
pub struct JsonContainsOperatorFilter {
    allowed: Vec<RequestedOperator>,
    shape: FilterValueShape,
}

impl JsonContainsOperatorFilter {
    /// A filter accepting `operators` beyond the implicit `is`.
    ///
    /// # Errors
    ///
    /// [`QueryBuilderError::UnsupportedOperator`] for any operator but `is` and `not`.
    pub fn new(
        operators: impl IntoIterator<Item = RequestedOperator>,
        shape: FilterValueShape,
    ) -> Result<Self, QueryBuilderError> {
        Ok(Self {
            allowed: equality_operators(operators, "JsonContainsOperatorFilter")?,
            shape,
        })
    }

    fn condition(&self, value: &FilterInput, property: &str) -> Option<Condition> {
        let parsed = RequestedFilterValues::parse(value, &self.allowed);
        if parsed.values.is_empty() {
            return None;
        }
        let usable: Vec<Value<'static>> = parsed
            .values
            .iter()
            .filter(|value| self.shape.matches(value))
            .filter_map(|value| match self.shape {
                FilterValueShape::Id | FilterValueShape::Boolean => self.shape.bind(value),
                FilterValueShape::Number => Some(value.parse::<i64>().map_or_else(
                    |_| Value::Double(value.parse().ok()),
                    |int| Value::BigInteger(Some(int)),
                )),
                FilterValueShape::Text
                | FilterValueShape::Uuid
                | FilterValueShape::Date
                | FilterValueShape::Timestamp => FilterValueShape::Text.bind(value),
            })
            .collect();
        if usable.is_empty() {
            return (!parsed.negated()).then(nothing);
        }

        Some(if parsed.negated() {
            db::all(
                usable
                    .into_iter()
                    .map(|item| !col(property).json_contains(item) | col(property).is_null())
                    .collect::<Vec<_>>(),
            )
        } else {
            db::any(
                usable
                    .into_iter()
                    .map(|item| col(property).json_contains(item))
                    .collect::<Vec<_>>(),
            )
        })
    }
}

impl<M> Filter<M> for JsonContainsOperatorFilter {
    fn apply(&self, query: Builder<M>, value: &FilterInput, property: &str) -> Builder<M> {
        query.filter(self.condition(value, property))
    }
}
