use laravel::config::Section;
use laravel::context::Context;
use package_toolkit_for_rust_laravel::config::ConfigError;

use crate::enums::UnknownParameterMode;

/// The `query-builder` settings. As in the PHP twin, none comes from the environment: they are
/// the frozen wire contract, changed in code with `config.section_mut::<QueryBuilderConfig>()`.
#[derive(Clone, Debug, Section)]
pub struct QueryBuilderConfig {
    /// The filter parameter: `filter[<name>]=<value>` (`parameters.filter`). Blank means `filter`.
    #[section(default = "filter")]
    pub filter_parameter: String,

    /// The sort parameter: `sort=-created_at,name` (`parameters.sort`). Blank means `sort`.
    #[section(default = "sort")]
    pub sort_parameter: String,

    /// The paginator's page parameter (`pagination.page_name`). Blank means `page`.
    #[section(default = "page")]
    pub page_name: String,

    /// The page-size parameter (`pagination.per_page_name`). Blank means `per_page`.
    #[section(default = "per_page")]
    pub per_page_name: String,

    /// The page size when `per_page` is absent or invalid (`pagination.default_per_page`);
    /// `None` is 20, or `max_per_page` when that is lower. Above `max_per_page`, the app refuses
    /// to start.
    pub default_per_page: Option<u64>,

    /// The largest page size (`pagination.max_per_page`, at least 1).
    #[section(default = 100)]
    pub max_per_page: u64,

    /// What an un-allow-listed filter key does (`mode.unknown_filter`).
    #[section(default = UnknownParameterMode::Reject)]
    pub unknown_filter: UnknownParameterMode,

    /// What an un-allow-listed sort key does (`mode.unknown_sort`).
    #[section(default = UnknownParameterMode::Reject)]
    pub unknown_sort: UnknownParameterMode,

    /// The most comma or array items honoured per filter value (`limits.max_filter_values`, at
    /// least 1).
    #[section(default = 50)]
    pub max_filter_values: usize,

    /// The most characters kept per filter value (`limits.max_value_length`, at least 1).
    #[section(default = 255)]
    pub max_value_length: usize,

    /// The most allow-listed sorts one request applies (`limits.max_sorts`, at least 1).
    #[section(default = 5)]
    pub max_sorts: usize,
}

impl QueryBuilderConfig {
    /// The running application's settings; the defaults outside one.
    pub fn current() -> Self {
        Context::current()
            .and_then(|_| laravel::config().get::<Self>().cloned())
            .unwrap_or_default()
    }

    /// The filter parameter name.
    pub fn filter_parameter(&self) -> &str {
        or_default(&self.filter_parameter, "filter")
    }

    /// The sort parameter name.
    pub fn sort_parameter(&self) -> &str {
        or_default(&self.sort_parameter, "sort")
    }

    /// The page parameter name.
    pub fn page_name(&self) -> &str {
        or_default(&self.page_name, "page")
    }

    /// The page-size parameter name.
    pub fn per_page_name(&self) -> &str {
        or_default(&self.per_page_name, "per_page")
    }

    /// The default page size: the configured one, else 20 capped at the maximum.
    pub fn default_per_page(&self) -> u64 {
        self.default_per_page.unwrap_or_else(|| self.max_per_page.min(20))
    }

    /// The startup check: every limit at least 1, and a default page size within the maximum.
    pub fn check(&self) -> Result<(), ConfigError> {
        let limits = [
            ("query-builder.pagination.max_per_page", self.max_per_page),
            ("query-builder.limits.max_filter_values", self.max_filter_values as u64),
            ("query-builder.limits.max_value_length", self.max_value_length as u64),
            ("query-builder.limits.max_sorts", self.max_sorts as u64),
        ];
        for (key, value) in limits {
            if value < 1 {
                return Err(ConfigError::invalid(key, value, "expected an integer of at least 1"));
            }
        }
        if let Some(default) = self.default_per_page
            && !(1..=self.max_per_page).contains(&default)
        {
            return Err(ConfigError::invalid(
                "query-builder.pagination.default_per_page",
                default,
                format!("expected an integer between 1 and {}", self.max_per_page),
            ));
        }
        Ok(())
    }
}

/// `value`, or `default` when it is blank.
fn or_default<'a>(value: &'a str, default: &'a str) -> &'a str {
    if value.trim().is_empty() { default } else { value }
}
