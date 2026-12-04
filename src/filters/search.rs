use laravel::db::sqlx::AssertSqlSafe;
use laravel::db::{self, Builder, Condition, Driver, Expr, col};
use laravel_database::db::BuilderInternals;

use super::{Filter, like_literal};
use crate::config::QueryBuilderConfig;
use crate::data::{FilterInput, FilterScalar};
use crate::error::{InvalidFilterDeclaration, QueryBuilderError};

/// One search box across several columns: the rows where any column contains the phrase.
///
/// - **One phrase.** A comma is part of it (`Smith, John` is searched as typed). It is capped at
///   `limits.max_value_length` and trimmed; an empty phrase adds no constraint. No operator prefix
///   is read.
/// - **Literal text.** `%`, `_` and `\` are escaped, `ilike` on PostgreSQL, `like` elsewhere.
/// - **Grouped.** `(a like ? or b like ?)`, AND-ed with the other filters.
/// - **Columns** are bare or table-qualified (`users.name`). List the ones that aren't text in
///   `as_text`: MySQL then compares them as `cast(… as char)`. PostgreSQL compares every operand
///   as text already, and SQLite needs no cast.
#[derive(Clone, Debug)]
pub struct SearchFilter {
    columns: Vec<String>,
    as_text: Vec<String>,
    max_value_length: Option<usize>,
}

impl SearchFilter {
    /// A search across `columns`, comparing those in `as_text` as text.
    ///
    /// # Errors
    ///
    /// [`InvalidFilterDeclaration`] for no columns, a column that isn't a plain name, or an
    /// `as_text` column that isn't searched.
    pub fn new<C: Into<String>, T: Into<String>>(
        columns: impl IntoIterator<Item = C>,
        as_text: impl IntoIterator<Item = T>,
    ) -> Result<Self, QueryBuilderError> {
        let mut unique: Vec<String> = Vec::new();
        for column in columns.into_iter().map(Into::into) {
            if !is_column(&column) {
                return Err(InvalidFilterDeclaration::NotAColumn(column).into());
            }
            if !unique.contains(&column) {
                unique.push(column);
            }
        }
        if unique.is_empty() {
            return Err(InvalidFilterDeclaration::NoColumns.into());
        }
        let mut cast: Vec<String> = Vec::new();
        for column in as_text.into_iter().map(Into::into) {
            if !unique.contains(&column) {
                return Err(InvalidFilterDeclaration::AsTextNotSearched {
                    column,
                    columns: unique,
                }
                .into());
            }
            if !cast.contains(&column) {
                cast.push(column);
            }
        }

        Ok(Self {
            columns: unique,
            as_text: cast,
            max_value_length: None,
        })
    }

    /// Cap the phrase at `max` characters instead of the application's `limits.max_value_length`
    /// (a [`QueryBuilder`](crate::QueryBuilder) passes its own settings here).
    #[must_use]
    pub fn max_value_length(mut self, max: usize) -> Self {
        self.max_value_length = Some(max);
        self
    }

    /// The column as an expression, cast to text on MySQL/MariaDB when it is in `as_text`.
    fn column(&self, column: &str, driver: Option<Driver>) -> Expr {
        if self.as_text.iter().any(|cast| cast == column) && matches!(driver, Some(Driver::MySql | Driver::MariaDb)) {
            // The name passed `is_column` (letters, digits, `_`, one `.`), so quoting each part
            // in backticks is the whole of the escaping it needs.
            let quoted = column
                .split('.')
                .map(|part| format!("`{part}`"))
                .collect::<Vec<_>>()
                .join(".");
            return db::expr(db::raw!(AssertSqlSafe(format!("cast({quoted} as char)"))));
        }
        col(column)
    }
}

impl<M> Filter<M> for SearchFilter {
    fn apply(&self, query: Builder<M>, value: &FilterInput, _property: &str) -> Builder<M> {
        let max = self
            .max_value_length
            .unwrap_or_else(|| QueryBuilderConfig::current().max_value_length);
        let Some(phrase) = phrase(value, max) else {
            return query;
        };
        let driver = query.driver().ok();
        let conditions: Vec<Condition> = self
            .columns
            .iter()
            .map(|column| like_literal(self.column(column, driver), "%", &phrase, "%"))
            .collect();
        query.filter(db::any(conditions))
    }
}

/// A bare or table-qualified name: nothing an expression could hide in.
fn is_column(column: &str) -> bool {
    let mut parts = column.split('.');
    let valid = |part: &str| {
        let mut characters = part.chars();
        characters
            .next()
            .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
            && characters.all(|character| character.is_ascii_alphanumeric() || character == '_')
    };
    match (parts.next(), parts.next(), parts.next()) {
        (Some(name), None, None) => valid(name),
        (Some(table), Some(name), None) => valid(table) && valid(name),
        _ => false,
    }
}

/// The phrase to search for: the comma split rejoined, capped, trimmed; `None` when no text is
/// left.
fn phrase(value: &FilterInput, max_length: usize) -> Option<String> {
    let text = value
        .items()
        .iter()
        .map(|scalar| match scalar {
            FilterScalar::Text(text) => text.clone(),
            FilterScalar::Bool(flag) => flag.to_string(),
        })
        .collect::<Vec<_>>()
        .join(",");
    let capped: String = text.chars().take(max_length.max(1)).collect();
    let phrase = capped.trim_matches(is_mb_trim).to_owned();
    if phrase.replace(',', "").trim_matches(is_mb_trim).is_empty() {
        None
    } else {
        Some(phrase)
    }
}

/// The characters PHP's `mb_trim` removes.
fn is_mb_trim(character: char) -> bool {
    character.is_whitespace() || character == '\0' || character == '\u{180E}'
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_columns_as_plain_names() {
        assert!(is_column("name"));
        assert!(is_column("users.name"));
        assert!(!is_column("a.b.c"));
        assert!(!is_column("1name"));
        assert!(!is_column("lower(name)"));
        assert!(!is_column(""));
    }

    #[test]
    fn rejoins_caps_and_trims_the_phrase() {
        let value = FilterInput::List(vec!["Smith".into(), " John\u{a0}".into()]);
        assert_eq!(phrase(&value, 255).as_deref(), Some("Smith, John"));
        assert_eq!(phrase(&value, 3).as_deref(), Some("Smi"));
        assert_eq!(phrase(&FilterInput::List(vec!["".into(), "".into()]), 255), None);
        assert_eq!(phrase(&FilterInput::from(true), 255).as_deref(), Some("true"));
    }
}
