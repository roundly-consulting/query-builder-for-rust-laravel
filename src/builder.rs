//! The query builder: an allow-list applied to a request.

use laravel::db::Builder;
use laravel::http::Request;
use laravel::model::Model;

use crate::allowed_filter::AllowedFilter;
use crate::config::QueryBuilderConfig;
use crate::enums::{SortDirection, UnknownParameterMode};
use crate::error::QueryBuilderError;
use crate::request::QueryBuilderRequest;
use crate::sorts::{AllowedSort, FieldSort, Sort};

/// Declare which filters and sorts a request may use, then [`build`](Self::build) the query.
///
/// ```ignore
/// let posts = QueryBuilder::new(Post::query(), &request)
///     .allowed_filters([AllowedFilter::exact("status"), AllowedFilter::partial("title")])
///     .allowed_sorts(["created_at", "title"])
///     .default_sort("-created_at")
///     .build()?
///     .get()
///     .await?;
/// ```
///
/// `build` reads the request once: an un-allow-listed key answers `400` (or is dropped in
/// `ignore` mode), every requested allow-listed filter adds its constraint (a declared
/// [`trashed`](AllowedFilter::trashed) filter applies its default even when the request doesn't
/// name it), and the requested
/// sorts (or the default sort) order the rows. The result is a plain `db::Builder`, so the
/// allow-list can't change after the request was applied.
pub struct QueryBuilder<M> {
    subject: Builder<M>,
    raw_query: String,
    config: Option<QueryBuilderConfig>,
    filters: Vec<AllowedFilter<M>>,
    sorts: Vec<AllowedSort<M>>,
    default_sort: Option<String>,
}

impl<M: 'static> QueryBuilder<M> {
    /// Filter and sort `subject` by the request's query string.
    pub fn new(subject: Builder<M>, request: &Request) -> Self {
        Self::from_query_string(subject, request.uri().query().unwrap_or_default())
    }

    /// Filter and sort `subject` by a raw, still percent-encoded query string (`filter[a]=b&sort=c`).
    pub fn from_query_string(subject: Builder<M>, raw_query: impl Into<String>) -> Self {
        Self {
            subject,
            raw_query: raw_query.into(),
            config: None,
            filters: Vec::new(),
            sorts: Vec::new(),
            default_sort: None,
        }
    }

    /// Use these settings instead of the application's.
    #[must_use]
    pub fn with_config(mut self, config: QueryBuilderConfig) -> Self {
        self.config = Some(config);
        self
    }

    /// Allow these filters. A plain name is an [`exact`](AllowedFilter::exact) filter; a name
    /// declared again replaces the earlier declaration in place.
    #[must_use]
    pub fn allowed_filters<F: Into<AllowedFilter<M>>>(mut self, filters: impl IntoIterator<Item = F>) -> Self {
        for filter in filters.into_iter().map(Into::into) {
            match self
                .filters
                .iter_mut()
                .find(|existing| existing.name() == filter.name())
            {
                Some(existing) => *existing = filter,
                None => self.filters.push(filter),
            }
        }
        self
    }

    /// Allow these sorts. A plain name is a [`field`](AllowedSort::field) sort; a name declared
    /// again replaces the earlier declaration in place.
    #[must_use]
    pub fn allowed_sorts<S: Into<AllowedSort<M>>>(mut self, sorts: impl IntoIterator<Item = S>) -> Self {
        for sort in sorts.into_iter().map(Into::into) {
            match self.sorts.iter_mut().find(|existing| existing.name() == sort.name()) {
                Some(existing) => *existing = sort,
                None => self.sorts.push(sort),
            }
        }
        self
    }

    /// The sort when the request asks for none that applies: `-created_at,name`. A name outside
    /// the allow-list sorts by that column.
    #[must_use]
    pub fn default_sort(mut self, sort: impl Into<String>) -> Self {
        self.default_sort = Some(sort.into());
        self
    }

    /// Apply the request to the query.
    ///
    /// # Errors
    ///
    /// - [`QueryBuilderError::UnknownFilter`] / [`UnknownSort`](QueryBuilderError::UnknownSort)
    ///   (`400`) for an un-allow-listed key in `reject` mode;
    /// - [`QueryBuilderError::UnsupportedOperator`] /
    ///   [`InvalidFilterDeclaration`](QueryBuilderError::InvalidFilterDeclaration) for a filter
    ///   declared with something it can't do, on every request.
    pub fn build(self) -> Result<Builder<M>, QueryBuilderError> {
        let config = self.config.clone().unwrap_or_else(QueryBuilderConfig::current);
        let request = QueryBuilderRequest::parse_with(&self.raw_query, &config);
        let resolved = self
            .filters
            .iter()
            .map(|filter| {
                filter
                    .resolve(&config)
                    .map(|resolved| (filter.name().to_owned(), resolved))
            })
            .collect::<Result<Vec<_>, _>>()?;

        // Filters.
        let allowed: Vec<String> = resolved.iter().map(|(name, _)| name.clone()).collect();
        let unknown: Vec<String> = request
            .filter_keys()
            .into_iter()
            .filter(|key| !allowed.contains(key))
            .collect();
        if !unknown.is_empty() && config.unknown_filter == UnknownParameterMode::Reject {
            return Err(QueryBuilderError::UnknownFilter { unknown, allowed });
        }
        let requested = request.filters();
        let mut query = self.subject.clone();
        for (name, filter) in &resolved {
            if let Some((_, value)) = requested.iter().find(|(key, _)| key == name) {
                query = filter.apply(query, value);
            } else if let Some(value) = filter.absent_value() {
                query = filter.apply(query, &value);
            }
        }

        // Sorts: only an allow-listed sort takes a place under the cap, and tokens past the cap
        // are never read.
        let mut applicable: Vec<(&AllowedSort<M>, SortDirection)> = Vec::new();
        let mut unknown: Vec<String> = Vec::new();
        for sort in request.sorts() {
            match self.sorts.iter().find(|allowed| allowed.name() == sort.property) {
                Some(allowed) => {
                    applicable.push((allowed, sort.direction));
                    if applicable.len() >= request.max_sorts() {
                        break;
                    }
                }
                None => unknown.push(sort.property),
            }
        }
        if !unknown.is_empty() && config.unknown_sort == UnknownParameterMode::Reject {
            return Err(QueryBuilderError::UnknownSort {
                unknown,
                allowed: self.sorts.iter().map(|sort| sort.name().to_owned()).collect(),
            });
        }
        if applicable.is_empty() {
            return Ok(self.apply_default_sort(query));
        }
        for (sort, direction) in applicable {
            query = sort.apply(query, direction);
        }
        Ok(query)
    }

    fn apply_default_sort(&self, mut query: Builder<M>) -> Builder<M> {
        let Some(default) = &self.default_sort else {
            return query;
        };
        for token in default.split(',').filter(|token| !token.is_empty()) {
            let property = token.trim_start_matches('-');
            let direction = SortDirection::from_token(token);
            query = match self.sorts.iter().find(|sort| sort.name() == property) {
                Some(sort) => sort.apply(query, direction),
                None => FieldSort.apply(query, direction, property),
            };
        }
        query
    }
}

impl<M: Model + 'static> QueryBuilder<M> {
    /// Filter and sort every `M` by the request's query string.
    pub fn for_model(request: &Request) -> Self {
        Self::new(package_toolkit_for_rust_laravel::database::query::<M>(), request)
    }
}
