//! Shared test helpers.

#![allow(dead_code, clippy::missing_panics_doc)]

use laravel::db::{self, Json, Values};
use laravel::model::{HasMany, create, model};
use laravel::testing::prelude::*;
use query_builder_for_rust_laravel::QueryBuilderServiceProvider;
use serde_json::Value;

pub const DIR: &str = env!("CARGO_MANIFEST_DIR");

laravel::db::migrations!(fn fixture_migrations = "tests/migrations");

/// A post, the host model of the feature tests.
#[model(table = "posts")]
pub struct Post {
    pub id: i64,
    pub title: String,
    pub status: Option<String>,
    pub views: i64,
    pub active: bool,
    pub owner_id: Option<i64>,
    pub r#ref: Option<laravel::str::Uuid>,
    pub tags: Option<Json<Value>>,
    pub deleted_at: Option<laravel::time::Timestamp>,
    pub published_on: Option<laravel::time::civil::Date>,

    #[has_many]
    pub comments: HasMany<Comment>,
}

/// A comment on a post.
#[model(table = "comments")]
pub struct Comment {
    pub id: i64,
    pub post_id: i64,
    pub body: String,
}

/// A test application with the package and a fresh database: in-memory SQLite, unless the
/// process names one (`DB_CONNECTION` + `DATABASE_URL`, as the PostgreSQL CI leg does).
pub fn configure() -> laravel::foundation::ApplicationBuilder {
    let builder = testing_for_rust_laravel::app::configure(DIR, QueryBuilderServiceProvider);
    let builder = if std::env::var_os("DB_CONNECTION").is_some() {
        builder
    } else {
        builder.with_envs([("DB_CONNECTION", "sqlite"), ("DATABASE_URL", "sqlite::memory:")])
    };
    builder.with_migrations(fixture_migrations()).refresh_database()
}

/// [`configure`]d and created.
pub fn create() -> Application {
    configure().create()
}

/// Whether the test database is SQLite (the default) rather than a CI leg's engine.
pub fn on_sqlite() -> bool {
    db::default_connection().is_ok_and(|connection| connection.driver() == db::Driver::Sqlite)
}

/// A golden contract fixture.
pub fn golden(name: &str) -> Value {
    testing_for_rust_laravel::goldens::json(DIR, &format!("contract/{name}.json"))
}

/// The cases of a golden list.
pub fn cases(value: &Value) -> &Vec<Value> {
    value["cases"]
        .as_array()
        .unwrap_or_else(|| panic!("no cases in {value}"))
}

/// A string field of a golden case.
pub fn text<'a>(case: &'a Value, key: &str) -> &'a str {
    case[key]
        .as_str()
        .unwrap_or_else(|| panic!("missing [{key}] in {case}"))
}

/// A list of strings of a golden case.
pub fn texts(case: &Value, key: &str) -> Vec<String> {
    case[key]
        .as_array()
        .unwrap_or_else(|| panic!("missing [{key}] in {case}"))
        .iter()
        .map(|item| item.as_str().unwrap_or_else(|| panic!("not text: {item}")).to_owned())
        .collect()
}

/// Seed the posts the feature tests filter:
///
/// | id | title        | status | views | active | owner | ref | tags            | trashed | comments |
/// |----|--------------|--------|-------|--------|-------|-----|-----------------|---------|----------|
/// | 1  | Alpha launch | open   | 0     | true   | 10    | A   | `[php,rust]` |         | great    |
/// | 2  | 50% off      | closed | 5     | false  |       |     | `[rust]`       |         |          |
/// | 3  | Gamma ray    |        | 10    | true   | 20    | B   |                 |         | spam,ok  |
/// | 4  | a_b marker   | draft  | 100   | false  | 10    | A   | `[1,2]`         | yes     |          |
pub async fn seed_posts() -> laravel::Result<()> {
    let uuid = |text: &str| text.parse::<laravel::str::Uuid>().ok();
    let a = "a0eebc99-9c0b-4ef8-bb6d-6bb9bd380a11";
    let b = "b1ffcd88-8d1a-4ef8-bb6d-6bb9bd380a22";
    let rows = [
        (
            1,
            "Alpha launch",
            Some("open"),
            0,
            true,
            Some(10),
            uuid(a),
            Some(serde_json::json!(["php", "rust"])),
            false,
        ),
        (
            2,
            "50% off",
            Some("closed"),
            5,
            false,
            None,
            None,
            Some(serde_json::json!(["rust"])),
            false,
        ),
        (3, "Gamma ray", None, 10, true, Some(20), uuid(b), None, false),
        (
            4,
            "a_b marker",
            Some("draft"),
            100,
            false,
            Some(10),
            uuid(a),
            Some(serde_json::json!([1, 2])),
            true,
        ),
    ];
    for (id, title, status, views, active, owner_id, reference, tags, trashed) in rows {
        create!(Post {
            id,
            title: title.to_owned(),
            status: status.map(str::to_owned),
            views,
            active,
            owner_id,
            r#ref: reference,
            tags: tags.map(Json),
            deleted_at: trashed.then(laravel::time::Timestamp::now),
            // Posts 1 and 2 are published: 2024-01-15 and 2024-06-01.
            published_on: match id {
                1 => Some(laravel::time::civil::date(2024, 1, 15)),
                2 => Some(laravel::time::civil::date(2024, 6, 1)),
                _ => None,
            },
        })
        .await?;
    }
    for (post_id, body) in [(1, "great"), (3, "spam"), (3, "ok")] {
        db::table("comments")
            .insert(Values::new().set("post_id", post_id).set("body", body))
            .await?;
    }
    Ok(())
}
