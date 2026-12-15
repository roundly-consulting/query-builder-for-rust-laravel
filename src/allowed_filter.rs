//! The filter allow-list entry.

use std::sync::Arc;

use laravel::db::{Builder, Condition};
use laravel::model::{Model, Relation};

use crate::config::QueryBuilderConfig;
use crate::data::FilterInput;
use crate::enums::{FilterOperator, FilterValueShape, RequestedOperator};
use crate::error::{InvalidFilterDeclaration, QueryBuilderError};
use crate::filters::{
    CallbackFilter, ExactFilter, FILTER_SENTINEL_NONE, Filter, JsonContainsOperatorFilter, NullableOperatorFilter,
    OperatorFilter, PartialFilter, RelationOperatorFilter, RequestedOperatorFilter, ScopeFilter, SearchFilter,
    TrashedFilter,
};

type RelationFactory<M> = Arc<
    dyn Fn(FilterValueShape, Vec<RequestedOperator>, Option<String>) -> Result<Arc<dyn Filter<M>>, QueryBuilderError>
        + Send
        + Sync,
>;

/// What a filter was declared as; turned into its [`Filter`] when the query is built.
enum Spec<M> {
    Exact(Option<FilterValueShape>),
    Partial {
        leading: bool,
        trailing: bool,
    },
    Search {
        columns: Vec<String>,
        as_text: Vec<String>,
    },
    Operator(FilterOperator, Option<FilterValueShape>),
    Requested {
        operators: Vec<RequestedOperator>,
        partial_by_default: bool,
        shape: FilterValueShape,
    },
    Nullable {
        shape: FilterValueShape,
        operators: Vec<RequestedOperator>,
        sentinel: String,
    },
    Relation {
        factory: RelationFactory<M>,
        shape: FilterValueShape,
        operators: Vec<RequestedOperator>,
        sentinel: Option<String>,
    },
    JsonContains {
        operators: Vec<RequestedOperator>,
        shape: FilterValueShape,
    },
    Trashed,
    Built(Arc<dyn Filter<M>>),
}

impl<M> Clone for Spec<M> {
    fn clone(&self) -> Self {
        match self {
            Self::Exact(shape) => Self::Exact(*shape),
            Self::Partial { leading, trailing } => Self::Partial {
                leading: *leading,
                trailing: *trailing,
            },
            Self::Search { columns, as_text } => Self::Search {
                columns: columns.clone(),
                as_text: as_text.clone(),
            },
            Self::Operator(operator, shape) => Self::Operator(*operator, *shape),
            Self::Requested {
                operators,
                partial_by_default,
                shape,
            } => Self::Requested {
                operators: operators.clone(),
                partial_by_default: *partial_by_default,
                shape: *shape,
            },
            Self::Nullable {
                shape,
                operators,
                sentinel,
            } => Self::Nullable {
                shape: *shape,
                operators: operators.clone(),
                sentinel: sentinel.clone(),
            },
            Self::Relation {
                factory,
                shape,
                operators,
                sentinel,
            } => Self::Relation {
                factory: Arc::clone(factory),
                shape: *shape,
                operators: operators.clone(),
                sentinel: sentinel.clone(),
            },
            Self::JsonContains { operators, shape } => Self::JsonContains {
                operators: operators.clone(),
                shape: *shape,
            },
            Self::Trashed => Self::Trashed,
            Self::Built(filter) => Self::Built(Arc::clone(filter)),
        }
    }
}

impl<M> Spec<M> {
    /// The kind, as a declaration error names it.
    const fn kind(&self) -> &'static str {
        match self {
            Self::Exact(_) => "an exact filter",
            Self::Partial { .. } => "a partial filter",
            Self::Search { .. } => "a search filter",
            Self::Operator(..) => "an operator filter",
            Self::Requested { .. } => "an operators filter",
            Self::Nullable { .. } => "a nullable filter",
            Self::Relation { .. } => "a relation filter",
            Self::JsonContains { .. } => "a JSON contains filter",
            Self::Trashed => "a trashed filter",
            Self::Built(_) => "a callback, scope or custom filter",
        }
    }
}

/// A filter a request may name: its public name, the column (or scope, or relation) it works on,
/// and the strategy that builds its condition.
///
/// Optional settings are modifiers (`.shape(..)`, `.allow(..)`, `.sentinel(..)`,
/// `.partial_by_default()`, `.booleans()`, `.internal_name(..)`). A declaration a filter can't
/// honour (a modifier its kind doesn't take, an operator it can't perform, a search without
/// columns) makes [`QueryBuilder::build`](crate::QueryBuilder::build) fail on every request, so it
/// surfaces in development.
pub struct AllowedFilter<M> {
    name: String,
    internal_name: String,
    spec: Spec<M>,
    booleans: bool,
    error: Option<QueryBuilderError>,
}

impl<M> Clone for AllowedFilter<M> {
    fn clone(&self) -> Self {
        Self {
            name: self.name.clone(),
            internal_name: self.internal_name.clone(),
            spec: self.spec.clone(),
            booleans: self.booleans,
            error: self.error.clone(),
        }
    }
}

impl<M> std::fmt::Debug for AllowedFilter<M> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AllowedFilter")
            .field("name", &self.name)
            .field("internal_name", &self.internal_name)
            .field("kind", &self.spec.kind())
            .finish_non_exhaustive()
    }
}

impl<M: 'static> AllowedFilter<M> {
    fn declared(name: impl Into<String>, spec: Spec<M>) -> Self {
        let name = name.into();
        Self {
            internal_name: name.clone(),
            name,
            spec,
            booleans: false,
            error: None,
        }
    }

    /// Equality on the column: `filter[status]=open`, a comma list is `in (…)`.
    pub fn exact(name: impl Into<String>) -> Self {
        Self::declared(name, Spec::Exact(None))
    }

    /// Exact match on a boolean column: `true` / `false` / `1` / `0` in any letter case,
    /// compared as a real boolean; any other value matches nothing. Shorthand for
    /// [`operators`](Self::operators) with none and the `Boolean` shape; use that to offer `not:`.
    pub fn boolean(name: impl Into<String>) -> Self {
        Self::operators(name, []).shape(FilterValueShape::Boolean)
    }

    /// `%value%`, escaped; a comma list is an OR.
    pub fn partial(name: impl Into<String>) -> Self {
        Self::declared(
            name,
            Spec::Partial {
                leading: true,
                trailing: true,
            },
        )
    }

    /// Anchored prefix match: `value%`.
    pub fn begins_with(name: impl Into<String>) -> Self {
        Self::declared(
            name,
            Spec::Partial {
                leading: false,
                trailing: true,
            },
        )
    }

    /// Anchored suffix match: `%value`.
    pub fn ends_with(name: impl Into<String>) -> Self {
        Self::declared(
            name,
            Spec::Partial {
                leading: true,
                trailing: false,
            },
        )
    }

    /// One search box across `columns`: the rows where any of them contains the phrase. List in
    /// `as_text` the columns that aren't text (see [`SearchFilter`]).
    pub fn search<C: Into<String>, T: Into<String>>(
        name: impl Into<String>,
        columns: impl IntoIterator<Item = C>,
        as_text: impl IntoIterator<Item = T>,
    ) -> Self {
        Self::declared(
            name,
            Spec::Search {
                columns: columns.into_iter().map(Into::into).collect(),
                as_text: as_text.into_iter().map(Into::into).collect(),
            },
        )
    }

    /// A fixed comparison chosen here, never read from the request.
    pub fn operator(name: impl Into<String>, operator: FilterOperator) -> Self {
        Self::declared(name, Spec::Operator(operator, None))
    }

    /// A filter whose operator the client may choose from `operators`:
    /// `filter[views]=gte:500`. A bare value stays equality (or `contains` with
    /// [`partial_by_default`](Self::partial_by_default)); declare the column's
    /// [`shape`](Self::shape) when it isn't text.
    pub fn operators(name: impl Into<String>, operators: impl IntoIterator<Item = RequestedOperator>) -> Self {
        Self::declared(
            name,
            Spec::Requested {
                operators: operators.into_iter().collect(),
                partial_by_default: false,
                shape: FilterValueShape::Text,
            },
        )
    }

    /// Exact match on a nullable column with a sentinel for "unset" (`none`) and `not:`.
    pub fn nullable(name: impl Into<String>) -> Self {
        Self::declared(
            name,
            Spec::Nullable {
                shape: FilterValueShape::Text,
                operators: vec![RequestedOperator::Not],
                sentinel: FILTER_SENTINEL_NONE.to_owned(),
            },
        )
    }

    /// Membership in a JSON array column, with `not:`.
    pub fn json_contains(name: impl Into<String>) -> Self {
        Self::declared(
            name,
            Spec::JsonContains {
                operators: vec![RequestedOperator::Not],
                shape: FilterValueShape::Text,
            },
        )
    }

    /// The soft-delete toggle (`filter[trashed]=with|only`) on `column`, for a query without a
    /// model (`db::table`); a model query takes [`trashed`](Self::trashed). Qualify the column
    /// (`posts.deleted_at`) when the query joins another table that has one.
    pub fn trashed_on(column: impl Into<String>) -> Self {
        let mut filter = Self::declared("trashed", Spec::Trashed);
        filter.internal_name = column.into();
        filter
    }

    /// Narrow by a scope: a function from the value to a condition, as Laravel Rust scopes are
    /// written.
    pub fn scope(name: impl Into<String>, scope: impl Fn(&FilterInput) -> Condition + Send + Sync + 'static) -> Self {
        Self::declared(name, Spec::Built(Arc::new(ScopeFilter::new(scope))))
    }

    /// Run `callback(query, value, property)`.
    pub fn callback(
        name: impl Into<String>,
        callback: impl Fn(Builder<M>, &FilterInput, &str) -> Builder<M> + Send + Sync + 'static,
    ) -> Self {
        Self::declared(name, Spec::Built(Arc::new(CallbackFilter::new(callback))))
    }

    /// Run a host-defined [`Filter`].
    pub fn custom(name: impl Into<String>, filter: impl Filter<M> + 'static) -> Self {
        Self::declared(name, Spec::Built(Arc::new(filter)))
    }

    /// The public name a request uses.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The column, scope or relation the filter works on.
    pub fn property(&self) -> &str {
        &self.internal_name
    }

    /// The column (or property) when it differs from the public name.
    #[must_use]
    pub fn internal_name(mut self, internal_name: impl Into<String>) -> Self {
        if matches!(self.spec, Spec::Search { .. } | Spec::Relation { .. }) {
            return self.refuse("internal_name");
        }
        self.internal_name = internal_name.into();
        self
    }

    /// What the column holds: a value of another shape matches nothing, and a value binds as the
    /// column's type (PostgreSQL compares typed parameters strictly, so a `bigint`, `uuid` or
    /// `boolean` column needs it). For `exact`, `operator`, `operators`, `nullable`, `relation` and
    /// `json_contains` filters.
    #[must_use]
    pub fn shape(mut self, shape: FilterValueShape) -> Self {
        match &mut self.spec {
            Spec::Exact(current) | Spec::Operator(_, current) => *current = Some(shape),
            Spec::Requested { shape: current, .. }
            | Spec::Nullable { shape: current, .. }
            | Spec::Relation { shape: current, .. }
            | Spec::JsonContains { shape: current, .. } => *current = shape,
            _ => return self.refuse("shape"),
        }
        self
    }

    /// The operators a request may name, replacing the filter's default set. For `operators`,
    /// `nullable`, `relation` and `json_contains` filters.
    #[must_use]
    pub fn allow(mut self, operators: impl IntoIterator<Item = RequestedOperator>) -> Self {
        match &mut self.spec {
            Spec::Requested { operators: current, .. }
            | Spec::Nullable { operators: current, .. }
            | Spec::Relation { operators: current, .. }
            | Spec::JsonContains { operators: current, .. } => *current = operators.into_iter().collect(),
            _ => return self.refuse("allow"),
        }
        self
    }

    /// The value that means "unset" (default `none` on a nullable filter; a relation filter has
    /// none until one is set). For `nullable` and `relation` filters.
    #[must_use]
    pub fn sentinel(mut self, sentinel: impl Into<String>) -> Self {
        match &mut self.spec {
            Spec::Nullable { sentinel: current, .. } => *current = sentinel.into(),
            Spec::Relation { sentinel: current, .. } => *current = Some(sentinel.into()),
            _ => return self.refuse("sentinel"),
        }
        self
    }

    /// A bare value is a `contains` match rather than equality (a free-text search field). For
    /// `operators` filters.
    #[must_use]
    pub fn partial_by_default(mut self) -> Self {
        match &mut self.spec {
            Spec::Requested { partial_by_default, .. } => *partial_by_default = true,
            _ => return self.refuse("partial_by_default"),
        }
        self
    }

    /// Hand the filter `true` / `false` / `1` / `0` as real booleans (other values stay text). For
    /// `scope`, `callback` and `custom` filters.
    #[must_use]
    pub fn booleans(mut self) -> Self {
        if !matches!(self.spec, Spec::Built(_)) {
            return self.refuse("booleans");
        }
        self.booleans = true;
        self
    }

    fn refuse(mut self, modifier: &'static str) -> Self {
        self.error.get_or_insert_with(|| {
            InvalidFilterDeclaration::UnsupportedModifier {
                filter: self.name.clone(),
                kind: self.spec.kind(),
                modifier,
            }
            .into()
        });
        self
    }

    /// The strategy, or the declaration's error. `config` is the builder's settings, which a
    /// search filter caps its phrase with.
    pub(crate) fn resolve(&self, config: &QueryBuilderConfig) -> Result<ResolvedFilter<M>, QueryBuilderError> {
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        let filter: Arc<dyn Filter<M>> = match &self.spec {
            Spec::Exact(None) => Arc::new(ExactFilter::new()),
            Spec::Exact(Some(shape)) => Arc::new(ExactFilter::shaped(*shape)),
            Spec::Partial { leading, trailing } => Arc::new(PartialFilter::new(*leading, *trailing)),
            Spec::Search { columns, as_text } => {
                Arc::new(SearchFilter::new(columns.clone(), as_text.clone())?.max_value_length(config.max_value_length))
            }
            Spec::Operator(operator, shape) => {
                let filter = OperatorFilter::new(*operator);
                Arc::new(shape.map_or(filter, |shape| filter.shaped(shape)))
            }
            Spec::Requested {
                operators,
                partial_by_default,
                shape,
            } => Arc::new(RequestedOperatorFilter::new(
                operators.clone(),
                *partial_by_default,
                *shape,
            )?),
            Spec::Nullable {
                shape,
                operators,
                sentinel,
            } => Arc::new(NullableOperatorFilter::new(
                *shape,
                operators.clone(),
                sentinel.clone(),
            )?),
            Spec::Relation {
                factory,
                shape,
                operators,
                sentinel,
            } => factory(*shape, operators.clone(), sentinel.clone())?,
            Spec::JsonContains { operators, shape } => {
                Arc::new(JsonContainsOperatorFilter::new(operators.clone(), *shape)?)
            }
            Spec::Trashed => Arc::new(TrashedFilter),
            Spec::Built(filter) => Arc::clone(filter),
        };

        Ok(ResolvedFilter {
            filter,
            property: self.internal_name.clone(),
            booleans: self.booleans,
            // PHP keeps `SoftDeletingScope` unless the request lifts it; Laravel Rust has no such
            // scope, so a declared trashed filter states that default itself.
            applies_when_absent: matches!(self.spec, Spec::Trashed),
        })
    }
}

impl<M: Model> AllowedFilter<M> {
    /// The soft-delete toggle (`filter[trashed]=with|only`) on the model's qualified
    /// `<table>.deleted_at`, so a join with another soft-deleting table stays unambiguous (PHP's
    /// `getQualifiedDeletedAtColumn()`). As in PHP, declaring it hides trashed rows by default: a
    /// request that doesn't name it (or sends any other value) gets the rows that aren't trashed.
    /// [`internal_name`](Self::internal_name) names another column.
    pub fn trashed() -> Self {
        Self::trashed_on(format!("{}.deleted_at", M::META.table))
    }

    /// Match on a relation: `has` for a value, "has none of these" for `not:`. `column` is the
    /// qualified column inside the relation (`labels.id`). Add a [`sentinel`](Self::sentinel)
    /// where "related to nothing" is a question the list asks.
    pub fn relation<R: Relation<M>>(name: impl Into<String>, relation: R, column: impl Into<String>) -> Self {
        let column = column.into();
        let factory: RelationFactory<M> = Arc::new(move |shape, operators, sentinel| {
            let filter = RelationOperatorFilter::new(relation, column.clone(), shape, operators, sentinel)?;
            Ok(Arc::new(filter) as Arc<dyn Filter<M>>)
        });
        Self::declared(
            name,
            Spec::Relation {
                factory,
                shape: FilterValueShape::Text,
                operators: vec![RequestedOperator::Not],
                sentinel: None,
            },
        )
    }
}

impl<M: 'static> From<&str> for AllowedFilter<M> {
    fn from(name: &str) -> Self {
        Self::exact(name)
    }
}

impl<M: 'static> From<String> for AllowedFilter<M> {
    fn from(name: String) -> Self {
        Self::exact(name)
    }
}

/// A declared filter, ready to apply.
pub(crate) struct ResolvedFilter<M> {
    filter: Arc<dyn Filter<M>>,
    property: String,
    booleans: bool,
    applies_when_absent: bool,
}

impl<M> ResolvedFilter<M> {
    /// The value the filter applies with when the request doesn't name it: an empty value for the
    /// trashed filter (its default), `None` for every other filter.
    pub(crate) fn absent_value(&self) -> Option<FilterInput> {
        self.applies_when_absent.then(|| FilterInput::from(""))
    }

    pub(crate) fn apply(&self, query: Builder<M>, value: &FilterInput) -> Builder<M> {
        if self.booleans {
            self.filter.apply(query, &value.with_booleans(), &self.property)
        } else {
            self.filter.apply(query, value, &self.property)
        }
    }
}
