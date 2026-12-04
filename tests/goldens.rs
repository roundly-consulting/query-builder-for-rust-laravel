//! The shared contracts, driven from the PHP twin's fixtures (`./parity.sh --rust`).

#![allow(missing_docs)]

mod common;

use common::{cases, golden, text, texts};
use laravel::db::{self, Value as DbValue, Values};
use laravel::testing::prelude::*;
use query_builder_for_rust_laravel::{
    AllowedFilter, FilterInput, FilterValueShape, QueryBuilder, QueryBuilderConfig, QueryBuilderError,
    QueryBuilderRequest, RequestedFilterValues, RequestedOperator, ShapedValue, SortDirection, UnknownParameterMode,
};
use serde_json::{Value, json};

fn operators(names: &[String]) -> Vec<RequestedOperator> {
    names
        .iter()
        .map(|name| RequestedOperator::from_token(name).unwrap_or_else(|| panic!("unknown operator {name}")))
        .collect()
}

#[test]
fn the_filter_wire_parses_as_on_every_stack() {
    let fixture = testing_for_rust_laravel::goldens::json(common::DIR, "wire-cases.json");
    for case in cases(&fixture) {
        let raw = text(case, "raw");
        // The comma split is the request reader's job; applying it here puts every stack at the
        // same point in the pipeline (as the PHP twin's WireFixtureTest does).
        let input = if raw.contains(',') {
            FilterInput::from(raw.split(',').collect::<Vec<_>>())
        } else {
            FilterInput::from(raw)
        };
        let parsed = RequestedFilterValues::parse(&input, &operators(&texts(case, "offered")));
        let operator = parsed.operator.unwrap_or(RequestedOperator::Is);
        assert_eq!(operator.as_str(), text(case, "operator"), "{}", text(case, "name"));
        assert_eq!(parsed.values, texts(case, "values"), "{}", text(case, "name"));
    }
}

#[test]
fn the_wire_table_is_the_php_twins_copy() {
    // `wire-cases.json` lives in the PHP twin's `fixtures/`, outside what `./parity.sh` syncs, so
    // it is copied by hand; this pins the copy wherever the twin is checked out next to us.
    let twin = std::path::Path::new(common::DIR).join("../query-builder-for-laravel/fixtures/wire-cases.json");
    if let Ok(expected) = std::fs::read(&twin) {
        let copy = std::fs::read(std::path::Path::new(common::DIR).join("tests/goldens/wire-cases.json"));
        assert_eq!(
            copy.ok(),
            Some(expected),
            "tests/goldens/wire-cases.json drifted from the PHP twin"
        );
    }
}

#[test]
fn every_value_shape_matches_as_on_every_stack() {
    for case in cases(&golden("shape-cases")) {
        let shape: FilterValueShape =
            serde_json::from_value(case["shape"].clone()).unwrap_or_else(|error| panic!("{error}: {case}"));
        let value = text(case, "value");
        let matches = case["matches"].as_bool();
        assert_eq!(Some(shape.matches(value)), matches, "{case}");
        if let Some(cast) = case.get("cast") {
            assert_eq!(
                shape.cast(value),
                ShapedValue::Bool(cast.as_bool() == Some(true)),
                "{case}"
            );
        }
    }
}

/// The sorts a builder applies, read back from the compiled SQL's `order by`.
fn applied_sorts(sql: &str) -> Vec<Value> {
    let Some((_, order)) = sql.split_once(" order by ") else {
        return Vec::new();
    };
    order
        .split(", ")
        .map(|term| {
            let (column, direction) = term.rsplit_once(' ').unwrap_or((term, "asc"));
            json!({ "key": column.trim_matches(['`', '"']), "desc": direction == "desc" })
        })
        .collect()
}

// The test needs the application's context (the default connection), not awaits.
#[allow(clippy::unused_async)]
#[laravel::test(app = common::create)]
async fn the_sort_grammar_applies_as_on_every_stack(app: Application) -> laravel::Result<()> {
    let _ = &app;
    for case in cases(&golden("sort-cases")) {
        let raw = format!(
            "sort={}",
            form_urlencoded::byte_serialize(text(case, "raw").as_bytes()).collect::<String>()
        );
        let offered = texts(case, "offered");
        let build = |mode| {
            let config = QueryBuilderConfig {
                unknown_sort: mode,
                ..QueryBuilderConfig::default()
            };
            QueryBuilder::from_query_string(db::table("posts"), raw.clone())
                .with_config(config)
                .allowed_sorts(offered.clone())
                .build()
        };

        let sql = build(UnknownParameterMode::Ignore)?.to_sql()?;
        assert_eq!(
            json!(applied_sorts(sql.text())),
            case["sorts"],
            "{}",
            text(case, "name")
        );

        let unknown = texts(case, "unknown");
        match build(UnknownParameterMode::Reject) {
            Ok(_) => assert!(unknown.is_empty(), "{}", text(case, "name")),
            Err(QueryBuilderError::UnknownSort {
                unknown: reported,
                allowed,
            }) => {
                assert_eq!(reported, unknown, "{}", text(case, "name"));
                assert_eq!(allowed, offered, "{}", text(case, "name"));
            }
            Err(error) => panic!("{}: {error}", text(case, "name")),
        }
    }
    Ok(())
}

#[test]
fn the_sort_reader_keeps_the_first_occurrence() {
    let request = QueryBuilderRequest::parse_with("sort=-views,views,title", &QueryBuilderConfig::default());
    let sorts = request.sorts();
    assert_eq!(sorts.len(), 2);
    assert_eq!(sorts[0].direction, SortDirection::Descending);
    assert_eq!(request.max_sorts(), 5);
}

/// The fixture's declarations, as the allow-list a host would write.
fn parity_filters(fixture: &Value) -> Vec<AllowedFilter<()>> {
    let declared = fixture["filters"].as_object().unwrap_or_else(|| panic!("no filters"));
    declared
        .iter()
        .map(|(name, filter)| {
            let shape: FilterValueShape =
                serde_json::from_value(filter["shape"].clone()).unwrap_or_else(|error| panic!("{error}"));
            let allowed = operators(&texts(filter, "operators"));
            let declared = if filter["nullable"].as_bool() == Some(true) {
                AllowedFilter::nullable(name.as_str()).allow(allowed)
            } else {
                AllowedFilter::operators(name.as_str(), allowed)
            };
            declared.internal_name(text(filter, "column")).shape(shape)
        })
        .collect()
}

/// The fixture row as values to insert, typed by the fixture's column list.
fn parity_row(fixture: &Value, row: &Value) -> Values {
    let columns = fixture["columns"].as_array().unwrap_or_else(|| panic!("no columns"));
    columns.iter().fold(Values::new(), |values, column| {
        let name = text(column, "name");
        let cell = &row[name];
        let value = match text(column, "type") {
            "bigint" => DbValue::BigInteger(cell.as_i64()),
            "boolean" => DbValue::Boolean(cell.as_bool()),
            "uuid" => DbValue::Uuid(cell.as_str().and_then(|uuid| uuid.parse().ok())),
            _ => DbValue::Text(cell.as_str().map(|text| text.to_owned().into())),
        };
        values.set(name, value)
    })
}

#[laravel::test(app = common::create)]
async fn every_shared_filter_case_returns_the_same_rows(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let fixture = golden("filter-sql-cases");
    assert_eq!(text(&fixture, "table"), "parity_items");
    assert_eq!(
        fixture["columns"],
        json!([
            {"name": "id", "type": "bigint", "nullable": false},
            {"name": "status", "type": "string", "nullable": false},
            {"name": "title", "type": "string", "nullable": false},
            {"name": "note", "type": "string", "nullable": true},
            {"name": "views", "type": "bigint", "nullable": false},
            {"name": "active", "type": "boolean", "nullable": false},
            {"name": "ref", "type": "uuid", "nullable": true},
            {"name": "owner_id", "type": "bigint", "nullable": true},
        ]),
        "tests/migrations' parity_items table no longer matches the fixture"
    );
    let rows: Vec<Values> = fixture["rows"]
        .as_array()
        .unwrap_or_else(|| panic!("no rows"))
        .iter()
        .map(|row| parity_row(&fixture, row))
        .collect();
    db::table("parity_items").insert(rows).await?;

    let sorts = texts(&fixture, "sorts");
    let mut failures = Vec::new();
    for case in cases(&fixture) {
        let name = text(case, "name");
        let built = QueryBuilder::from_query_string(db::table("parity_items"), text(case, "query"))
            .allowed_filters(parity_filters(&fixture))
            .allowed_sorts(sorts.clone())
            .default_sort(text(&fixture, "default_sort"))
            .build();
        match (built, case.get("error")) {
            (Ok(query), None) => {
                let ids: Vec<i64> = query.order_by(db::col("id").asc()).pluck("id").await?;
                if json!(ids) != case["ids"] {
                    failures.push(format!("{name}: got {ids:?}, want {}", case["ids"]));
                }
            }
            (Err(error), Some(expected)) => {
                let kind = match &error {
                    QueryBuilderError::UnknownFilter { .. } => "unknown_filter",
                    QueryBuilderError::UnknownSort { .. } => "unknown_sort",
                    _ => "other",
                };
                assert_eq!(Some(kind), expected.as_str(), "{name}");
                assert_eq!(laravel::Error::from(error.clone()).status().as_u16(), 400, "{name}");
                assert_eq!(error.to_string(), text(case, "message"), "{name}");
            }
            (Ok(_), Some(expected)) => failures.push(format!("{name}: no error, want {expected}")),
            (Err(error), None) => failures.push(format!("{name}: {error}")),
        }
    }
    assert!(
        failures.is_empty(),
        "{} case(s) differ:\n{}",
        failures.len(),
        failures.join("\n")
    );
    Ok(())
}
