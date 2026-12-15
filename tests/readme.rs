//! The README's usage example, run as written.

#![allow(missing_docs)]

mod common;

use common::{Post, configure, seed_posts};
use laravel::http::{Json, Request};
use laravel::testing::prelude::*;
use query_builder_for_rust_laravel::{
    AllowedFilter, FilterValueShape, QueryBuilder, QueryBuilderServiceProvider, RequestedOperator,
};

// GET /posts?filter[status]=not:draft&filter[views]=gte:100&filter[owner]=none&sort=-views
pub async fn index(request: Request) -> laravel::Result<Json<Vec<Post>>> {
    let posts = QueryBuilder::<Post>::for_model(&request)
        .allowed_filters([
            AllowedFilter::operators("status", [RequestedOperator::Not]),
            AllowedFilter::operators("views", [RequestedOperator::GreaterThanOrEqual]).shape(FilterValueShape::Id),
            AllowedFilter::nullable("owner")
                .internal_name("owner_id")
                .shape(FilterValueShape::Id),
            AllowedFilter::partial("title"),
        ])
        .allowed_sorts(["views", "title"])
        .default_sort("-views")
        .build()?
        .get()
        .await?;
    Ok(Json(posts))
}

/// The README's `main`, as written: compiled, never run (it would serve requests).
#[allow(dead_code)]
fn main_as_written() -> std::process::ExitCode {
    Application::configure()
        .with_providers(|providers| {
            providers.add(QueryBuilderServiceProvider);
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/posts", index);
            });
        })
        .run()
}

fn create() -> Application {
    configure()
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/posts", index);
            });
        })
        .create()
}

/// The ids in a JSON list of posts.
fn ids(body: &str) -> Vec<i64> {
    let posts: Vec<serde_json::Value> = serde_json::from_str(body).unwrap_or_else(|error| panic!("{error}: {body}"));
    posts.iter().filter_map(|post| post["id"].as_i64()).collect()
}

#[laravel::test(app = create)]
async fn the_readme_example_works(app: Application) -> laravel::Result<()> {
    seed_posts().await?;
    assert_eq!(ids(&app.get("/posts").await.assert_ok().text()), [4, 3, 2, 1]);
    assert_eq!(
        ids(&app
            .get("/posts?filter[status]=not:draft&filter[views]=gte:5&sort=title")
            .await
            .assert_ok()
            .text()),
        [2, 3]
    );
    assert_eq!(
        ids(&app.get("/posts?filter[owner]=none,20").await.assert_ok().text()),
        [3, 2]
    );
    app.get("/posts?filter[views]=gt:5").await.assert_ok();
    app.get("/posts?sort=id").await.assert_status(400);
    Ok(())
}
