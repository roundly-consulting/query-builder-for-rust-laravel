//! Sorts: the [`Sort`] trait, the column sort and the allow-list entry.

use std::sync::Arc;

use laravel::db::{Builder, col};

use crate::enums::SortDirection;

/// A sort: orders the query in a direction.
pub trait Sort<M>: Send + Sync {
    /// Order `query` by this sort in `direction`. `property` is the sort's internal name.
    fn apply(&self, query: Builder<M>, direction: SortDirection, property: &str) -> Builder<M>;
}

/// Orders by the column the property names.
#[derive(Clone, Copy, Debug, Default)]
pub struct FieldSort;

impl<M> Sort<M> for FieldSort {
    fn apply(&self, query: Builder<M>, direction: SortDirection, property: &str) -> Builder<M> {
        let column = col(property);
        query.order_by(match direction {
            SortDirection::Ascending => column.asc(),
            SortDirection::Descending => column.desc(),
        })
    }
}

/// A sort a request may name.
pub struct AllowedSort<M> {
    name: String,
    internal_name: String,
    sort: Arc<dyn Sort<M>>,
}

impl<M> Clone for AllowedSort<M> {
    fn clone(&self) -> Self {
        Self {
            name: self.name.clone(),
            internal_name: self.internal_name.clone(),
            sort: Arc::clone(&self.sort),
        }
    }
}

impl<M> std::fmt::Debug for AllowedSort<M> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AllowedSort")
            .field("name", &self.name)
            .field("internal_name", &self.internal_name)
            .finish_non_exhaustive()
    }
}

impl<M: 'static> AllowedSort<M> {
    /// Sort by the column `name` (or [`internal_name`](Self::internal_name)).
    pub fn field(name: impl Into<String>) -> Self {
        Self::custom(name, FieldSort)
    }

    /// Sort with a host-defined [`Sort`].
    pub fn custom(name: impl Into<String>, sort: impl Sort<M> + 'static) -> Self {
        let name = name.into();
        Self {
            internal_name: name.clone(),
            name,
            sort: Arc::new(sort),
        }
    }
}

impl<M> AllowedSort<M> {
    /// The column (or property) the sort works on, when it differs from the public name.
    #[must_use]
    pub fn internal_name(mut self, internal_name: impl Into<String>) -> Self {
        self.internal_name = internal_name.into();
        self
    }

    /// The public name a request uses.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Apply the sort in `direction`.
    pub fn apply(&self, query: Builder<M>, direction: SortDirection) -> Builder<M> {
        self.sort.apply(query, direction, &self.internal_name)
    }
}

impl<M: 'static> From<&str> for AllowedSort<M> {
    fn from(name: &str) -> Self {
        Self::field(name)
    }
}

impl<M: 'static> From<String> for AllowedSort<M> {
    fn from(name: String) -> Self {
        Self::field(name)
    }
}
