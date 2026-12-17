//! Validation of a filter parameter's value, past the operator prefix and sentinels the filter
//! answers itself.

use std::sync::Arc;

use laravel::validation::{Field, InputValue, RuleError, ValidationRule};

use crate::config::QueryBuilderConfig;
use crate::data::{FilterInput, FilterScalar, RequestedFilterValues};
use crate::enums::{FilterValueShape, RequestedOperator};

type Check = Arc<dyn Fn(&str) -> bool + Send + Sync>;

/// A rule for a `filter.<name>` field: strips the operator prefix the filter declared, skips its
/// sentinels, splits the comma list, and checks every value that remains.
///
/// Without it, an endpoint that validates `filter.level` as one of its levels would `422`
/// `not:debug`, a value the filter handles. Pass the same operators and sentinels the filter
/// declared: the two halves are one declaration.
///
/// ```ignore
/// #[laravel::query]
/// pub struct Filters {
///     #[validate(FilterValue::one_of(["debug", "info"], "The selected :attribute is invalid."))]
///     level: Option<String>,
///     #[validate(FilterValue::shape(FilterValueShape::Uuid, "The :attribute must be a uuid.").sentinels(["none"]))]
///     project: Option<String>,
/// }
/// ```
#[derive(Clone)]
pub struct FilterValue {
    check: Check,
    message: String,
    operators: Option<Vec<RequestedOperator>>,
    sentinels: Vec<String>,
    partial_by_default: bool,
}

impl std::fmt::Debug for FilterValue {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("FilterValue")
            .field("message", &self.message)
            .field("operators", &self.operators)
            .field("sentinels", &self.sentinels)
            .field("partial_by_default", &self.partial_by_default)
            .finish_non_exhaustive()
    }
}

impl FilterValue {
    /// A rule accepting each value `check` accepts, rejecting the field with `message` otherwise.
    pub fn new(check: impl Fn(&str) -> bool + Send + Sync + 'static, message: impl Into<String>) -> Self {
        Self {
            check: Arc::new(check),
            message: message.into(),
            operators: None,
            sentinels: Vec::new(),
            partial_by_default: false,
        }
    }

    /// A rule accepting the values of `shape`.
    pub fn shape(shape: FilterValueShape, message: impl Into<String>) -> Self {
        Self::new(move |value| shape.matches(value), message)
    }

    /// A rule accepting the listed values.
    pub fn one_of<T: Into<String>>(values: impl IntoIterator<Item = T>, message: impl Into<String>) -> Self {
        let values: Vec<String> = values.into_iter().map(Into::into).collect();
        Self::new(move |value| values.iter().any(|allowed| allowed == value), message)
    }

    /// The operators the filter declared; `not` alone when not given. The filter's default (`is`,
    /// or `contains` with [`partial_by_default`](Self::partial_by_default)) is always stripped.
    #[must_use]
    pub fn operators(mut self, operators: impl IntoIterator<Item = RequestedOperator>) -> Self {
        self.operators = Some(operators.into_iter().collect());
        self
    }

    /// The reserved values the filter answers itself (`none`).
    #[must_use]
    pub fn sentinels<T: Into<String>>(mut self, sentinels: impl IntoIterator<Item = T>) -> Self {
        self.sentinels = sentinels.into_iter().map(Into::into).collect();
        self
    }

    /// Mirror the filter's own flag: a bare value is a `contains` match.
    #[must_use]
    pub fn partial_by_default(mut self) -> Self {
        self.partial_by_default = true;
        self
    }

    /// The operators stripped off the first value.
    fn allowed(&self) -> Vec<RequestedOperator> {
        let default = if self.partial_by_default {
            RequestedOperator::Contains
        } else {
            RequestedOperator::Is
        };
        let mut allowed = vec![default];
        for operator in self.operators.clone().unwrap_or_else(|| vec![RequestedOperator::Not]) {
            if !allowed.contains(&operator) {
                allowed.push(operator);
            }
        }
        allowed
    }

    /// The first value the rule rejects, if any.
    pub fn first_rejected(&self, value: &InputValue) -> Option<String> {
        let parsed = RequestedFilterValues::parse(&split(value), &self.allowed());
        let limit = QueryBuilderConfig::current().max_filter_values.max(1);
        parsed
            .values
            .into_iter()
            .take(limit)
            .filter(|value| !self.sentinels.contains(value))
            .find(|value| !(self.check)(value))
    }
}

impl ValidationRule for FilterValue {
    // The trait is async; this check reads only the value.
    #[allow(clippy::unused_async_trait_impl)]
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        match field.value {
            Some(value) if self.first_rejected(value).is_some() => Err(field.reject(self.message.as_str())),
            _ => Ok(()),
        }
    }
}

/// The value as the request normaliser reads it: every string element split on commas.
fn split(value: &InputValue) -> FilterInput {
    let elements: Vec<&InputValue> = match value.as_array() {
        Some(items) => items.iter().collect(),
        None => vec![value],
    };
    let mut scalars = Vec::new();
    for element in elements {
        if let Some(text) = element.as_str() {
            scalars.extend(text.split(',').map(FilterScalar::from));
        } else if let Some(flag) = element.as_bool() {
            scalars.push(FilterScalar::Bool(flag));
        } else if let Some(number) = element.as_number() {
            scalars.push(FilterScalar::Text(number.to_string()));
        } else {
            scalars.push(FilterScalar::Text(String::new()));
        }
    }
    if scalars.len() == 1 {
        FilterInput::Single(scalars.remove(0))
    } else {
        FilterInput::List(scalars)
    }
}
