//! The builder around the filters: unknown keys, sorts, settings, the request reader, page sizes,
//! the value rule and the HTTP seam (the PHP twin's `QueryBuilder`, `UnknownParameter`,
//! `QueryBuilderRequest`, `HasPageSize`, `FilterValue` and `ServiceProvider` tests).

#![allow(missing_docs)]
// Several tests need only the application's context (config, translations, the connection).
#![allow(clippy::unused_async)]

mod common;

use common::{Post, configure, create, seed_posts};
use laravel::db::{self, col};
use laravel::http::Request;
use laravel::testing::prelude::*;
use laravel::validation::{InputValue, Rule, Rules, ValidationError};
use package_toolkit_for_rust_laravel::locale;
use query_builder_for_rust_laravel::{
    AllowedFilter, AllowedSort, FilterInput, FilterScalar, FilterValue, FilterValueShape, QueryBuilder,
    QueryBuilderConfig, QueryBuilderError, QueryBuilderRequest, RequestedOperator, Sort, SortDirection,
    UnknownParameterMode, key_list, page_size,
};
use serde_json::{Value, json};

const NONE: [String; 0] = [];

fn ignoring() -> QueryBuilderConfig {
    QueryBuilderConfig {
        unknown_filter: UnknownParameterMode::Ignore,
        unknown_sort: UnknownParameterMode::Ignore,
        ..QueryBuilderConfig::default()
    }
}

/// The compiled SQL for `query` against `posts`, sorted by `status` and `views`.
fn sql(query: &str, config: QueryBuilderConfig, default_sort: Option<&str>) -> Result<String, QueryBuilderError> {
    let builder = QueryBuilder::from_query_string(db::table("posts"), query)
        .with_config(config)
        .allowed_filters(["status"])
        .allowed_sorts(["status", "views"]);
    let builder = match default_sort {
        Some(sort) => builder.default_sort(sort),
        None => builder,
    };
    Ok(builder
        .build()?
        .to_sql()
        .unwrap_or_else(|error| panic!("{error}"))
        .text()
        .replace('"', "`"))
}

#[laravel::test(app = create)]
async fn unknown_keys_answer_400_or_are_dropped(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let rejected = sql(
        "filter[status]=a&filter[nope]=1&filter[nada]=2",
        QueryBuilderConfig::default(),
        None,
    );
    let Err(error) = rejected else { panic!("built") };
    assert_eq!(
        error.to_string(),
        "Requested filter(s) `nope, nada` are not allowed. Allowed filter(s) are `status`."
    );
    assert_eq!(laravel::Error::from(error).status().as_u16(), 400);

    let Err(error) = sql("sort=-title", QueryBuilderConfig::default(), None) else {
        panic!("built")
    };
    assert_eq!(
        error.to_string(),
        "Requested sort(s) `title` are not allowed. Allowed sort(s) are `status, views`."
    );

    let dropped = sql("filter[nope]=1&sort=-title,views", ignoring(), None)?;
    assert!(dropped.ends_with("order by `views` asc"), "{dropped}");

    locale::set("sk");
    let Err(error) = sql("filter[nope]=1", QueryBuilderConfig::default(), None) else {
        panic!("built")
    };
    assert_eq!(
        error.to_string(),
        "Požadované filtre `nope` nie sú povolené. Povolené filtre sú `status`."
    );
    locale::set("en");

    let many = (0..8)
        .map(|index| format!("filter[k{index}{}]=1", "x".repeat(70)))
        .collect::<Vec<_>>()
        .join("&");
    let Err(error) = sql(&many, QueryBuilderConfig::default(), None) else {
        panic!("built")
    };
    assert!(error.to_string().contains("…, k1x"), "{error}");
    assert!(error.to_string().contains(" …and 3 more`"), "{error}");
    Ok(())
}

#[laravel::test(app = create)]
async fn the_default_sort_applies_when_no_requested_sort_does(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let default = |query: &str| sql(query, ignoring(), Some("-views,,title"));
    assert!(default("")?.ends_with("order by `views` desc, `title` asc"));
    assert!(default("sort=-nope")?.ends_with("order by `views` desc, `title` asc"));
    assert!(default("sort=status,nope")?.ends_with("order by `status` asc"));
    assert!(!sql("", ignoring(), None)?.contains("order by"));

    let capped = QueryBuilderConfig {
        max_sorts: 1,
        ..ignoring()
    };
    assert!(sql("sort=nope,-views,status", capped, None)?.ends_with("order by `views` desc"));
    Ok(())
}

/// Sorts the other way round.
struct Reversed;

impl Sort<()> for Reversed {
    fn apply(&self, query: db::Builder, direction: SortDirection, property: &str) -> db::Builder {
        query.order_by(col(property).order(match direction {
            SortDirection::Ascending => db::Direction::Desc,
            SortDirection::Descending => db::Direction::Asc,
        }))
    }
}

#[laravel::test(app = create)]
async fn declarations_replace_by_name_and_map_to_columns(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let built = QueryBuilder::from_query_string(db::table("posts"), "filter[state]=open&sort=-name,size")
        .allowed_filters([
            AllowedFilter::exact("state"),
            AllowedFilter::partial("state").internal_name("status"),
        ])
        .allowed_sorts([
            AllowedSort::field("name").internal_name("title"),
            AllowedSort::custom("size", Reversed).internal_name("views"),
        ])
        .allowed_sorts(vec![String::from("views")])
        .build()?
        .to_sql()?;
    let text = built.text().replace('"', "`");
    assert!(text.contains("`status`") && text.contains("like"), "{text}");
    assert!(text.ends_with("order by `title` desc, `views` desc"), "{text}");
    let sort = AllowedSort::<()>::from("views");
    assert_eq!(sort.name(), "views");
    assert!(format!("{sort:?}").contains("views"));
    Ok(())
}

#[test]
fn the_request_reader_bounds_what_it_reads() {
    let config = QueryBuilderConfig {
        max_filter_values: 3,
        max_value_length: 4,
        ..QueryBuilderConfig::default()
    };
    let request = QueryBuilderRequest::parse_with(
        "filter=1&filter[a]=abcdef&filter[b]=1,2,3,4,5&filter[c][]=x,y&filter[c][]=z&sort[]=x",
        &config,
    );
    assert_eq!(request.filter_keys(), ["a", "b", "c"]);
    assert_eq!(request.filter("a"), Some(FilterInput::from("abcd")));
    assert_eq!(
        request.filter("b"),
        Some(FilterInput::List(vec!["1".into(), "2".into(), "3".into()]))
    );
    assert_eq!(
        request.filter("c"),
        Some(FilterInput::List(vec!["x".into(), "y".into(), "z".into()]))
    );
    assert_eq!(request.filter("d"), None);
    assert_eq!(request.sorts(), Vec::new());
    assert_eq!(request.filters().len(), 3);

    let nested = QueryBuilderRequest::parse_with("filter[c][x][]=w&filter[c][]=v", &config);
    assert_eq!(nested.filter("c"), Some(FilterInput::List(vec!["".into(), "v".into()])));

    let renamed = QueryBuilderConfig {
        filter_parameter: "where".to_owned(),
        sort_parameter: " ".to_owned(),
        ..QueryBuilderConfig::default()
    };
    let request = QueryBuilderRequest::parse_with("where[a]=1&filter[b]=2&sort=-a", &renamed);
    assert_eq!(request.filter_keys(), ["a"]);
    assert_eq!(request.sorts()[0].property, "a");
    // As PHP's `parse_str`: a later plain value replaces the array.
    assert_eq!(
        QueryBuilderRequest::parse_with("where[a]=1&where=1", &renamed).filter_keys(),
        NONE
    );
}

#[test]
fn key_lists_are_bounded() {
    let keys: Vec<String> = ["a", "b"].map(str::to_owned).to_vec();
    assert_eq!(key_list::summarize(&keys, 1, 64), "a …and 1 more");
}

async fn errors(rules: Rules, input: Value) -> Vec<String> {
    let Value::Object(input) = input else {
        panic!("not an object")
    };
    match rules.validate(&input).await {
        Ok(()) => Vec::new(),
        Err(ValidationError::Invalid(errors)) => {
            let rendered = serde_json::to_value(&errors).unwrap_or_default();
            let mut messages = Vec::new();
            collect(&rendered, &mut messages);
            messages
        }
        Err(error) => panic!("{error}"),
    }
}

fn collect(value: &Value, messages: &mut Vec<String>) {
    match value {
        Value::String(text) => messages.push(text.clone()),
        Value::Array(items) => items.iter().for_each(|item| collect(item, messages)),
        Value::Object(map) => map.values().for_each(|item| collect(item, messages)),
        _ => {}
    }
}

#[laravel::test(app = create)]
async fn the_value_rule_validates_past_the_operator_and_sentinels(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let level = |rule: FilterValue| Rules::new().field("level", [Rule::custom(rule)]);
    let one_of = || FilterValue::one_of(["debug", "info"], "The level is invalid.");
    assert_eq!(errors(level(one_of()), json!({"level": "not:debug"})).await, NONE);
    assert_eq!(errors(level(one_of()), json!({"level": "debug,info"})).await, NONE);
    assert_eq!(errors(level(one_of()), json!({"level": ["info", "debug"]})).await, NONE);
    assert_eq!(errors(level(one_of()), json!({})).await, NONE);
    assert_eq!(
        errors(level(one_of()), json!({"level": "is:trace"})).await,
        ["The level is invalid."]
    );
    assert_eq!(
        errors(level(one_of()), json!({"level": "gte:debug"})).await,
        ["The level is invalid."]
    );
    assert_eq!(
        errors(
            level(one_of().operators([RequestedOperator::GreaterThanOrEqual])),
            json!({"level": "gte:debug"})
        )
        .await,
        NONE
    );
    assert_eq!(
        errors(level(one_of().partial_by_default()), json!({"level": "contains:info"})).await,
        NONE
    );

    let uuid = || FilterValue::shape(FilterValueShape::Uuid, "The project must be a uuid.").sentinels(["none"]);
    assert_eq!(errors(level(uuid()), json!({"level": "none"})).await, NONE);
    assert_eq!(
        errors(level(uuid()), json!({"level": "nope"})).await,
        ["The project must be a uuid."]
    );
    assert_eq!(
        errors(level(uuid()), json!({"level": 7})).await,
        ["The project must be a uuid."]
    );
    let flag = FilterValue::shape(FilterValueShape::Boolean, "Not a flag.");
    assert_eq!(flag.first_rejected(&InputValue::from(true)), None);
    assert_eq!(flag.first_rejected(&InputValue::null()), None);
    assert!(format!("{flag:?}").contains("Not a flag."));

    let capped = FilterValue::new(|value| value != "bad", "Bad.");
    let values: Vec<String> = (0..60)
        .map(|index| if index < 55 { "ok".to_owned() } else { "bad".to_owned() })
        .collect();
    assert_eq!(capped.first_rejected(&InputValue::from(values.join(","))), None);
    Ok(())
}

#[laravel::test(app = create)]
async fn page_sizes_are_validated_and_resolved(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let rules = || page_size::rules(Rules::new());
    assert_eq!(errors(rules(), json!({"per_page": 50})).await, NONE);
    assert_eq!(errors(rules(), json!({"per_page": null})).await, NONE);
    assert_eq!(errors(rules(), json!({"per_page": 101})).await.len(), 1);
    assert_eq!(errors(rules(), json!({"per_page": 0})).await.len(), 1);
    // PHP's `integer` rule: a decimal or non-numeric page size is a 422, never truncated.
    assert_eq!(
        errors(rules(), json!({"per_page": "2.5"})).await,
        ["The per page field must be an integer."]
    );
    assert_eq!(errors(rules(), json!({"per_page": 2.5})).await.len(), 1);
    assert_eq!(errors(rules(), json!({"per_page": "05"})).await.len(), 1);
    assert_eq!(errors(rules(), json!({"per_page": "abc"})).await.len(), 2);
    assert_eq!(errors(rules(), json!({"per_page": " 7 "})).await, NONE);
    assert_eq!(errors(rules(), json!({"per_page": "+7"})).await, NONE);

    assert_eq!(page_size::resolve(None), 20);
    assert_eq!(page_size::resolve(Some(0)), 20);
    assert_eq!(page_size::resolve(Some(-5)), 20);
    assert_eq!(page_size::resolve(Some(30)), 30);
    assert_eq!(page_size::resolve(Some(500)), 100);
    assert_eq!(page_size::from_query_string("per_page=15abc"), 15);
    // PHP's `intval()` reads a leading float, exponent included, and truncates it.
    assert_eq!(page_size::from_query_string("per_page=1e2"), 100);
    assert_eq!(page_size::from_query_string("per_page=1.5e1"), 15);
    assert_eq!(page_size::from_query_string("per_page=12.7"), 12);
    assert_eq!(page_size::from_query_string("per_page=%2025.9x"), 25);
    // `$request->integer()` of a non-empty array is 1, as in PHP (the rules reject it first).
    assert_eq!(page_size::from_query_string("per_page[]=1"), 1);
    assert_eq!(page_size::from_query_string(""), 20);
    assert_eq!(page_size::page_name(), "page");
    Ok(())
}

fn create_tuned() -> Application {
    configure()
        .with_config(|config, _| {
            let section = config.section_mut::<QueryBuilderConfig>();
            section.default_per_page = Some(7);
            section.max_per_page = 10;
            section.per_page_name = "size".to_owned();
            section.page_name = "p".to_owned();
        })
        .create()
}

#[laravel::test(app = create_tuned)]
async fn the_settings_come_from_the_application(app: Application) -> laravel::Result<()> {
    let _ = &app;
    assert_eq!(page_size::from_query_string("size=9&per_page=3"), 9);
    assert_eq!(page_size::from_query_string("size=90"), 10);
    assert_eq!(page_size::resolve(None), 7);
    assert_eq!(page_size::page_name(), "p");
    assert_eq!(QueryBuilderConfig::current().default_per_page(), 7);
    assert_eq!(
        errors(page_size::rules(Rules::new()), json!({"size": 11})).await.len(),
        1
    );
    Ok(())
}

#[test]
fn the_defaults_match_the_php_twin() {
    let config = QueryBuilderConfig::default();
    assert_eq!(
        (
            config.filter_parameter(),
            config.sort_parameter(),
            config.page_name(),
            config.per_page_name()
        ),
        ("filter", "sort", "page", "per_page")
    );
    assert_eq!(config.default_per_page(), 20);
    assert_eq!(
        (
            config.max_per_page,
            config.max_filter_values,
            config.max_value_length,
            config.max_sorts
        ),
        (100, 50, 255, 5)
    );
    assert_eq!(
        (config.unknown_filter, config.unknown_sort),
        (UnknownParameterMode::Reject, UnknownParameterMode::Reject)
    );
    let low = QueryBuilderConfig {
        max_per_page: 8,
        ..config
    };
    assert_eq!(low.default_per_page(), 8);
    assert!(low.check().is_ok());
}

/// The error booting an app with `tune`d settings, if any.
fn boot_error(tune: fn(&mut QueryBuilderConfig)) -> Option<String> {
    let app = testing_for_rust_laravel::app::configure(
        common::DIR,
        query_builder_for_rust_laravel::QueryBuilderServiceProvider,
    )
    .with_config(move |config, _| tune(config.section_mut::<QueryBuilderConfig>()))
    .create();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()?;
    runtime.block_on(app.boot()).err().map(|error| format!("{error:#}"))
}

#[test]
fn invalid_settings_stop_the_app() {
    assert_eq!(boot_error(|_| {}), None);
    let zero = boot_error(|config| config.max_sorts = 0).unwrap_or_default();
    assert!(
        zero.contains("`query-builder.limits.max_sorts` is set to `0`, but expected an integer of at least 1"),
        "{zero}"
    );
    for tune in [
        (|config: &mut QueryBuilderConfig| config.max_per_page = 0) as fn(&mut QueryBuilderConfig),
        |config| config.max_filter_values = 0,
        |config| config.max_value_length = 0,
    ] {
        assert!(boot_error(tune).is_some());
    }
    let above = boot_error(|config| config.default_per_page = Some(101)).unwrap_or_default();
    assert!(above.contains("query-builder.pagination.default_per_page"), "{above}");
    assert!(boot_error(|config| config.default_per_page = Some(0)).is_some());
}

async fn index(request: Request) -> laravel::Result<String> {
    let posts = QueryBuilder::<Post>::for_model(&request)
        .allowed_filters([AllowedFilter::exact("status"), AllowedFilter::boolean("active")])
        .allowed_sorts(["views"])
        .default_sort("id")
        .build()?
        .limit(page_size::from_request(&request))
        .get()
        .await?;
    Ok(posts
        .iter()
        .map(|post| post.id.to_string())
        .collect::<Vec<_>>()
        .join(","))
}

async fn titles(request: Request) -> laravel::Result<String> {
    let posts = QueryBuilder::new(db::table("posts"), &request)
        .allowed_sorts(["views"])
        .build()?
        .pluck::<String>("title")
        .await?;
    Ok(posts.join("|"))
}

fn create_with_routes() -> Application {
    configure()
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/posts", index);
                route.get("/titles", titles);
            });
        })
        .create()
}

#[laravel::test(app = create_with_routes)]
async fn a_list_endpoint_reads_the_request(app: Application) -> laravel::Result<()> {
    seed_posts().await?;
    app.get("/posts").await.assert_ok().assert_see("1,2,3,4");
    app.get("/posts?filter[active]=true&sort=-views")
        .await
        .assert_ok()
        .assert_see("3,1");
    app.get("/posts?per_page=2&sort=-views")
        .await
        .assert_ok()
        .assert_see("4,3");
    app.get("/posts?filter%5Bstatus%5D=open,draft")
        .await
        .assert_ok()
        .assert_see("1,4");
    app.get("/posts?filter[nope]=1").await.assert_status(400);
    app.get("/titles?sort=-views")
        .await
        .assert_ok()
        .assert_see("a_b marker|Gamma ray|50% off|Alpha launch");
    Ok(())
}

#[test]
fn filter_values_convert_from_plain_values() {
    assert_eq!(FilterInput::from(true), FilterInput::Single(FilterScalar::Bool(true)));
    assert_eq!(FilterInput::from(String::from("a")).as_text(), Some("a"));
    // PHP's `(string)` cast of a boolean.
    assert_eq!(FilterInput::from(vec![true, false]).texts(), ["1", ""]);
}
