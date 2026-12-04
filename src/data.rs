//! The values a filter works with: the normalised request value, and its operator split.

use laravel::db::Value;

use crate::enums::{FilterValueShape, RequestedOperator, ShapedValue, SortDirection};

/// One element of a filter value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FilterScalar {
    /// Text, as the request sent it.
    Text(String),
    /// A boolean: only filters that opted in (`booleans()`) receive one, or code that calls a
    /// filter directly.
    Bool(bool),
}

impl FilterScalar {
    /// The text, if this is text.
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            Self::Bool(_) => None,
        }
    }

    /// Whether this is the empty string, which a filter reads as no value.
    pub fn is_empty(&self) -> bool {
        matches!(self, Self::Text(text) if text.is_empty())
    }

    /// The text PHP's `(string)` cast gives: a boolean is `1` or the empty string.
    pub(crate) fn php_string(&self) -> String {
        match self {
            Self::Text(text) => text.clone(),
            Self::Bool(true) => "1".to_owned(),
            Self::Bool(false) => String::new(),
        }
    }

    /// The text a shape check reads: a boolean is spelled out, never cast.
    pub(crate) fn spelled(&self) -> String {
        match self {
            Self::Text(text) => text.clone(),
            Self::Bool(flag) => flag.to_string(),
        }
    }

    /// The bound parameter, as the request holds it.
    pub(crate) fn value(&self) -> Value<'static> {
        match self {
            Self::Text(text) => Value::Text(Some(text.clone().into())),
            Self::Bool(flag) => Value::Boolean(Some(*flag)),
        }
    }
}

impl From<&str> for FilterScalar {
    fn from(text: &str) -> Self {
        Self::Text(text.to_owned())
    }
}

impl From<String> for FilterScalar {
    fn from(text: String) -> Self {
        Self::Text(text)
    }
}

impl From<bool> for FilterScalar {
    fn from(flag: bool) -> Self {
        Self::Bool(flag)
    }
}

impl From<ShapedValue> for FilterScalar {
    fn from(value: ShapedValue) -> Self {
        match value {
            ShapedValue::Text(text) => Self::Text(text),
            ShapedValue::Bool(flag) => Self::Bool(flag),
        }
    }
}

/// A normalised `filter[<name>]` value: one scalar, or the list a comma or `[]` made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FilterInput {
    /// One value (`filter[status]=open`).
    Single(FilterScalar),
    /// A list (`filter[status]=open,closed` or `filter[status][]=open`).
    List(Vec<FilterScalar>),
}

impl FilterInput {
    /// The elements: one for a single value.
    pub fn items(&self) -> &[FilterScalar] {
        match self {
            Self::Single(scalar) => std::slice::from_ref(scalar),
            Self::List(items) => items,
        }
    }

    /// Whether this is a list.
    pub const fn is_list(&self) -> bool {
        matches!(self, Self::List(_))
    }

    /// The single text value, if this is one.
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Single(scalar) => scalar.as_text(),
            Self::List(_) => None,
        }
    }

    /// The elements as text, as PHP's `(string)` cast gives them.
    pub fn texts(&self) -> Vec<String> {
        self.items().iter().map(FilterScalar::php_string).collect()
    }

    /// Each boolean spelling as a real boolean; every other value as it was.
    pub(crate) fn with_booleans(&self) -> Self {
        let convert = |scalar: &FilterScalar| match scalar {
            FilterScalar::Text(text) if FilterValueShape::Boolean.matches(text) => {
                FilterValueShape::Boolean.cast(text).into()
            }
            other => other.clone(),
        };
        match self {
            Self::Single(scalar) => Self::Single(convert(scalar)),
            Self::List(items) => Self::List(items.iter().map(convert).collect()),
        }
    }

    /// The present elements bound as `shape` holds them (no shape, or text, binds them as given);
    /// `None` when values were given but none fits the shape, so the filter must match nothing.
    pub(crate) fn shaped_values(&self, shape: Option<FilterValueShape>) -> Option<Vec<Value<'static>>> {
        let Some(shape) = shape.filter(|shape| *shape != FilterValueShape::Text) else {
            return Some(self.present_values());
        };
        let strings: Vec<String> = self
            .items()
            .iter()
            .filter(|scalar| !scalar.is_empty())
            .map(FilterScalar::spelled)
            .collect();
        let bound = RequestedFilterValues::bindable(&strings, shape);
        (strings.is_empty() || !bound.is_empty()).then_some(bound)
    }

    /// The elements that aren't empty, as bound parameters.
    pub(crate) fn present_values(&self) -> Vec<Value<'static>> {
        self.items()
            .iter()
            .filter(|scalar| !scalar.is_empty())
            .map(FilterScalar::value)
            .collect()
    }
}

impl From<&str> for FilterInput {
    fn from(text: &str) -> Self {
        Self::Single(text.into())
    }
}

impl From<String> for FilterInput {
    fn from(text: String) -> Self {
        Self::Single(text.into())
    }
}

impl From<bool> for FilterInput {
    fn from(flag: bool) -> Self {
        Self::Single(flag.into())
    }
}

impl<T: Into<FilterScalar>> From<Vec<T>> for FilterInput {
    fn from(items: Vec<T>) -> Self {
        Self::List(items.into_iter().map(Into::into).collect())
    }
}

/// One `filter[<name>]` value split into the operator the request named and what remains.
///
/// `operator` is `None` when the request named none, which is a different fact from naming `is`:
/// only `None` takes the filter's configured default.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequestedFilterValue {
    /// The operator the request named.
    pub operator: Option<RequestedOperator>,
    /// The value after the operator.
    pub value: String,
}

impl RequestedFilterValue {
    /// A split value.
    pub fn new(operator: Option<RequestedOperator>, value: impl Into<String>) -> Self {
        Self {
            operator,
            value: value.into(),
        }
    }

    /// The operator to apply: the one the request named, else `default`.
    pub fn operator_or(&self, default: RequestedOperator) -> RequestedOperator {
        self.operator.unwrap_or(default)
    }
}

/// A whole `filter[<name>]` parameter for the filters that take many values: the operator the
/// request named (read off the first element only) and the non-empty values that remain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequestedFilterValues {
    /// The operator the request named.
    pub operator: Option<RequestedOperator>,
    /// The values, empty ones dropped.
    pub values: Vec<String>,
}

impl RequestedFilterValues {
    /// Split a filter value, honouring only the operators `allowed` names.
    pub fn parse(raw: &FilterInput, allowed: &[RequestedOperator]) -> Self {
        let mut operator = None;
        let mut values: Vec<String> = Vec::with_capacity(raw.items().len());
        for (index, scalar) in raw.items().iter().enumerate() {
            match (index, scalar) {
                (0, FilterScalar::Text(first)) => {
                    let parsed = RequestedOperator::split(first, allowed);
                    operator = parsed.operator;
                    values.push(parsed.value);
                }
                _ => values.push(scalar.php_string()),
            }
        }
        values.retain(|value| !value.is_empty());

        Self { operator, values }
    }

    /// Whether the request asked for a negation.
    pub fn negated(&self) -> bool {
        self.operator == Some(RequestedOperator::Not)
    }

    /// Whether the sentinel is among the values.
    pub fn contains(&self, sentinel: &str) -> bool {
        self.values.iter().any(|value| value == sentinel)
    }

    /// The values with the sentinel removed.
    pub fn without(&self, sentinel: &str) -> Vec<String> {
        self.values.iter().filter(|value| *value != sentinel).cloned().collect()
    }

    /// The subset of `values` the column can hold, each as the column holds it.
    pub fn matching(values: &[String], shape: FilterValueShape) -> Vec<ShapedValue> {
        values
            .iter()
            .filter(|value| shape.matches(value))
            .map(|value| shape.cast(value))
            .collect()
    }

    /// The subset of `values` the column can hold, as bound parameters.
    pub(crate) fn bindable(values: &[String], shape: FilterValueShape) -> Vec<Value<'static>> {
        values.iter().filter_map(|value| shape.bind(value)).collect()
    }
}

/// One requested sort: the property and its direction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SortParameter {
    /// The public sort name.
    pub property: String,
    /// The direction.
    pub direction: SortDirection,
}
