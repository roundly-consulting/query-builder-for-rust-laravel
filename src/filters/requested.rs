use laravel::db::{Builder, Condition, Value};

use super::{Filter, compare, exact, not_equal, not_partial, nothing, partial, value_text};
use crate::data::{FilterInput, FilterScalar, RequestedFilterValues};
use crate::enums::{FilterValueShape, RequestedOperator};
use crate::error::QueryBuilderError;

/// A filter whose operator the client may choose, from the set declared here.
///
/// The wire is `filter[<name>]=<operator>:<value>`; a bare value keeps its default meaning
/// (equality, or `contains` for a search field). A token outside the declared set is part of the
/// value, so a hostile prefix only ever filters for its own text. With no operators declared it
/// behaves exactly like [`ExactFilter`](super::ExactFilter).
#[derive(Clone, Debug)]
pub struct RequestedOperatorFilter {
    default: RequestedOperator,
    allowed: Vec<RequestedOperator>,
    shape: FilterValueShape,
}

impl RequestedOperatorFilter {
    /// A filter accepting `operators` (plus its own default, always nameable).
    ///
    /// `partial_by_default` makes a bare value a `contains` match. A value that doesn't fit `shape`
    /// matches nothing instead of reaching the driver.
    ///
    /// # Errors
    ///
    /// [`QueryBuilderError::UnsupportedOperator`] for a LIKE-family operator on a typed shape:
    /// PostgreSQL can't run `ilike` against a uuid or bigint column.
    pub fn new(
        operators: impl IntoIterator<Item = RequestedOperator>,
        partial_by_default: bool,
        shape: FilterValueShape,
    ) -> Result<Self, QueryBuilderError> {
        let default = if partial_by_default {
            RequestedOperator::Contains
        } else {
            RequestedOperator::Is
        };
        let mut allowed = vec![default];
        for operator in operators {
            if !allowed.contains(&operator) {
                allowed.push(operator);
            }
        }
        if shape != FilterValueShape::Text
            && let Some(operator) = allowed.iter().copied().find(|operator| operator.is_partial())
        {
            return Err(QueryBuilderError::UnsupportedOperator {
                operator,
                supported: allowed
                    .iter()
                    .copied()
                    .filter(|operator| !operator.is_partial())
                    .collect(),
                filter: format!("A `{shape}`-shaped filter"),
            });
        }

        Ok(Self {
            default,
            allowed,
            shape,
        })
    }

    /// The operators a request may name.
    pub fn allowed(&self) -> &[RequestedOperator] {
        &self.allowed
    }

    /// The condition for `value`, or `None` for no constraint.
    fn condition(&self, value: &FilterInput, property: &str) -> Option<Condition> {
        let mut items = value.items().to_vec();
        let mut operator = self.default;
        // Only text carries an operator prefix; a boolean handed in directly is forwarded as it
        // is (and still shape-checked below).
        if let Some(FilterScalar::Text(first)) = items.first() {
            let parsed = RequestedOperator::split(first, &self.allowed);
            operator = parsed.operator_or(self.default);
            items[0] = FilterScalar::Text(parsed.value);
        }
        let present: Vec<FilterScalar> = items.into_iter().filter(|item| !item.is_empty()).collect();
        if present.is_empty() {
            return None;
        }
        let list = value.is_list();

        let values: Vec<Value<'static>> = if self.shape == FilterValueShape::Text {
            let values = present.iter().map(FilterScalar::value);
            if list {
                values.collect()
            } else {
                values.take(1).collect()
            }
        } else {
            let strings: Vec<String> = present
                .iter()
                .map(FilterScalar::spelled)
                .filter(|text| !text.is_empty())
                .collect();
            let bound = RequestedFilterValues::bindable(&strings, self.shape);
            if list {
                bound
            } else {
                bound.into_iter().take(1).collect()
            }
        };

        if values.is_empty() {
            // Nothing the column could hold: a negation excludes nothing, anything else matches
            // nothing.
            return (!operator.is_negation()).then(nothing);
        }

        let texts = || values.iter().map(value_text).collect::<Vec<_>>();
        match operator {
            RequestedOperator::Contains => partial(property, &texts(), true, true),
            RequestedOperator::StartsWith => partial(property, &texts(), false, true),
            RequestedOperator::NotContains => not_partial(property, &texts()),
            RequestedOperator::Not => not_equal(property, values),
            RequestedOperator::Is => exact(property, values, list),
            other => compare(property, other.to_filter_operator(), values, list),
        }
    }
}

impl<M> Filter<M> for RequestedOperatorFilter {
    fn apply(&self, query: Builder<M>, value: &FilterInput, property: &str) -> Builder<M> {
        query.filter(self.condition(value, property))
    }
}
