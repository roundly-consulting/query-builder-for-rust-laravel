//! Every filter kind against a seeded table (the PHP twin's `QueryBuilder`, `AllowedFilter`,
//! `BooleanFilter`, `EmptyFilterValue`, `SearchFilter` and `RequestedOperatorFilter` tests).

#![allow(missing_docs)]

mod common;

use std::sync::{Arc, Mutex};

use common::{Post, create, seed_posts};
use laravel::db::{Builder, col};
use laravel::testing::prelude::*;
use query_builder_for_rust_laravel::filters::{ExactFilter, PartialFilter};
use query_builder_for_rust_laravel::{
    AllowedFilter, Filter, FilterInput, FilterOperator, FilterScalar, FilterValueShape, InvalidFilterDeclaration,
    QueryBuilder, QueryBuilderConfig, QueryBuilderError, RequestedOperator,
};

/// The ids `filters` select for `query`, in id order.
async fn ids(query: &str, filters: Vec<AllowedFilter<Post>>) -> laravel::Result<Vec<i64>> {
    let built = QueryBuilder::from_query_string(Post::query(), query)
        .allowed_filters(filters)
        .build()?;
    built.order_by(Post::id.asc()).pluck(Post::id).await
}

/// The error `filters` answer `query` with.
fn error(query: &str, filters: Vec<AllowedFilter<Post>>) -> QueryBuilderError {
    match QueryBuilder::from_query_string(Post::query(), query)
        .allowed_filters(filters)
        .build()
    {
        Ok(_) => panic!("{query} built"),
        Err(error) => error,
    }
}

#[laravel::test(app = create)]
async fn exact_and_partial_filters_match_literal_values(app: Application) -> laravel::Result<()> {
    let _ = &app;
    seed_posts().await?;
    let status = || vec![AllowedFilter::exact("status")];
    assert_eq!(ids("filter[status]=open", status()).await?, [1]);
    assert_eq!(ids("filter[status]=open,closed", status()).await?, [1, 2]);
    assert_eq!(
        ids("filter[status][]=open&filter[status][]=draft", status()).await?,
        [1, 4]
    );
    assert_eq!(ids("filter[status]=,", status()).await?, [1, 2, 3, 4]);
    assert_eq!(ids("filter[status]=", status()).await?, [1, 2, 3, 4]);

    let from_name: Vec<AllowedFilter<Post>> = vec!["status".into()];
    assert_eq!(ids("filter[status]=closed", from_name).await?, [2]);

    let title = || vec![AllowedFilter::partial("title")];
    assert_eq!(ids("filter[title]=%25", title()).await?, [2]);
    assert_eq!(ids("filter[title]=a_b", title()).await?, [4]);
    assert_eq!(ids("filter[title]=AMMA", title()).await?, [3]);
    assert_eq!(ids("filter[title]=ray,launch", title()).await?, [1, 3]);
    assert_eq!(ids("filter[title]=true", title()).await?, Vec::<i64>::new());

    assert_eq!(
        ids("filter[title]=alpha", vec![AllowedFilter::begins_with("title")]).await?,
        [1]
    );
    assert_eq!(
        ids("filter[title]=launch", vec![AllowedFilter::begins_with("title")]).await?,
        Vec::<i64>::new()
    );
    assert_eq!(
        ids("filter[title]=LAUNCH", vec![AllowedFilter::ends_with("title")]).await?,
        [1]
    );

    let named = vec![AllowedFilter::exact("state").internal_name("status")];
    assert_eq!(ids("filter[state]=draft", named).await?, [4]);
    Ok(())
}

#[laravel::test(app = create)]
async fn a_fixed_operator_compares_in_code(app: Application) -> laravel::Result<()> {
    let _ = &app;
    seed_posts().await?;
    let at_least =
        || vec![AllowedFilter::operator("views", FilterOperator::GreaterThanOrEqual).shape(FilterValueShape::Id)];
    assert_eq!(ids("filter[views]=10", at_least()).await?, [3, 4]);
    assert_eq!(ids("filter[views]=100,0", at_least()).await?, [1, 2, 3, 4]);
    assert_eq!(ids("filter[views]=gte:10", at_least()).await?, Vec::<i64>::new());
    assert_eq!(ids("filter[views]=abc,10", at_least()).await?, [3, 4]);
    let exact_views = || vec![AllowedFilter::exact("views").shape(FilterValueShape::Id)];
    assert_eq!(ids("filter[views]=10", exact_views()).await?, [3]);
    assert_eq!(ids("filter[views]=abc", exact_views()).await?, Vec::<i64>::new());
    assert_eq!(ids("filter[views]=,", exact_views()).await?, [1, 2, 3, 4]);
    let exact_text = vec![AllowedFilter::exact("status").shape(FilterValueShape::Text)];
    assert_eq!(ids("filter[status]=open", exact_text).await?, [1]);

    let below = vec![AllowedFilter::operator("views", FilterOperator::LessThan).shape(FilterValueShape::Id)];
    assert_eq!(ids("filter[views]=10", below).await?, [1, 2]);
    let not = || vec![AllowedFilter::operator("status", FilterOperator::NotEqual)];
    assert_eq!(ids("filter[status]=open", not()).await?, [2, 4]);
    assert_eq!(ids("filter[status]=open,closed", not()).await?, [4]);
    // A value that fits no shape matches nothing, so its negation excludes nothing.
    let not_owner = || {
        vec![
            AllowedFilter::operator("owner", FilterOperator::NotEqual)
                .internal_name("owner_id")
                .shape(FilterValueShape::Id),
        ]
    };
    assert_eq!(ids("filter[owner]=abc", not_owner()).await?, [1, 2, 3, 4]);
    for (operator, expected) in [
        (FilterOperator::Equal, vec![3]),
        (FilterOperator::GreaterThan, vec![4]),
        (FilterOperator::LessThanOrEqual, vec![1, 2, 3]),
    ] {
        assert_eq!(
            ids(
                "filter[views]=10",
                vec![AllowedFilter::operator("views", operator).shape(FilterValueShape::Id)]
            )
            .await?,
            expected
        );
    }
    Ok(())
}

#[laravel::test(app = create)]
async fn a_client_chooses_among_the_declared_operators(app: Application) -> laravel::Result<()> {
    let _ = &app;
    seed_posts().await?;
    let views = || {
        vec![
            AllowedFilter::operators(
                "views",
                [
                    RequestedOperator::Not,
                    RequestedOperator::GreaterThan,
                    RequestedOperator::LessThanOrEqual,
                ],
            )
            .shape(FilterValueShape::Id),
        ]
    };
    assert_eq!(ids("filter[views]=gt:5", views()).await?, [3, 4]);
    assert_eq!(ids("filter[views]=lte:5", views()).await?, [1, 2]);
    assert_eq!(ids("filter[views]=not:5", views()).await?, [1, 3, 4]);
    assert_eq!(ids("filter[views]=5,10", views()).await?, [2, 3]);
    assert_eq!(ids("filter[views]=abc", views()).await?, Vec::<i64>::new());
    assert_eq!(ids("filter[views]=not:abc", views()).await?, [1, 2, 3, 4]);
    assert_eq!(ids("filter[views]=gte:5", views()).await?, Vec::<i64>::new());

    let title = || {
        vec![
            AllowedFilter::operators("title", [RequestedOperator::NotContains, RequestedOperator::StartsWith])
                .partial_by_default(),
        ]
    };
    assert_eq!(ids("filter[title]=ray", title()).await?, [3]);
    assert_eq!(ids("filter[title]=ncontains:a", title()).await?, [2]);
    assert_eq!(ids("filter[title]=starts:gam", title()).await?, [3]);
    assert_eq!(ids("filter[title]=is:ray", title()).await?, Vec::<i64>::new());
    assert_eq!(ids("filter[title]=contains:ray", title()).await?, [3]);

    let refs = vec![AllowedFilter::operators("ref", [RequestedOperator::Not]).shape(FilterValueShape::Uuid)];
    assert_eq!(
        ids("filter[ref]=A0EEBC99-9C0B-4EF8-BB6D-6BB9BD380A11", refs).await?,
        [1, 4]
    );

    match error(
        "",
        vec![AllowedFilter::operators("views", [RequestedOperator::Contains]).shape(FilterValueShape::Id)],
    ) {
        QueryBuilderError::UnsupportedOperator { operator, .. } => assert_eq!(operator, RequestedOperator::Contains),
        other => panic!("{other}"),
    }
    assert_eq!(
        error(
            "",
            vec![AllowedFilter::operators("on", [RequestedOperator::StartsWith]).shape(FilterValueShape::Boolean)]
        )
        .to_string(),
        "A `boolean`-shaped filter cannot perform the `starts` operator; it supports is."
    );
    Ok(())
}

#[laravel::test(app = create)]
async fn a_boolean_column_reads_booleans(app: Application) -> laravel::Result<()> {
    let _ = &app;
    seed_posts().await?;
    let active = || vec![AllowedFilter::boolean("active")];
    assert_eq!(ids("filter[active]=TRUE", active()).await?, [1, 3]);
    assert_eq!(ids("filter[active]=0", active()).await?, [2, 4]);
    assert_eq!(ids("filter[active]=true,false", active()).await?, [1, 2, 3, 4]);
    assert_eq!(ids("filter[active]=yes", active()).await?, Vec::<i64>::new());
    assert_eq!(ids("filter[active]=not:true", active()).await?, Vec::<i64>::new());

    let negatable = vec![
        AllowedFilter::operators("on", [RequestedOperator::Not])
            .internal_name("active")
            .shape(FilterValueShape::Boolean),
    ];
    assert_eq!(ids("filter[on]=not:true", negatable).await?, [2, 4]);
    Ok(())
}

#[laravel::test(app = create)]
async fn a_nullable_filter_answers_its_sentinel(app: Application) -> laravel::Result<()> {
    let _ = &app;
    seed_posts().await?;
    let owner = || {
        vec![
            AllowedFilter::nullable("owner")
                .internal_name("owner_id")
                .shape(FilterValueShape::Id),
        ]
    };
    assert_eq!(ids("filter[owner]=none", owner()).await?, [2]);
    assert_eq!(ids("filter[owner]=not:none", owner()).await?, [1, 3, 4]);
    assert_eq!(ids("filter[owner]=10", owner()).await?, [1, 4]);
    assert_eq!(ids("filter[owner]=10,none", owner()).await?, [1, 2, 4]);
    assert_eq!(ids("filter[owner]=not:10", owner()).await?, [2, 3]);
    assert_eq!(ids("filter[owner]=not:10,none", owner()).await?, [3]);
    assert_eq!(ids("filter[owner]=abc", owner()).await?, Vec::<i64>::new());
    assert_eq!(ids("filter[owner]=abc,none", owner()).await?, [2]);
    assert_eq!(ids("filter[owner]=,", owner()).await?, [1, 2, 3, 4]);

    let custom = vec![AllowedFilter::nullable("status").sentinel("null")];
    assert_eq!(ids("filter[status]=null", custom).await?, [3]);
    let fixed = vec![AllowedFilter::nullable("status").allow([])];
    assert_eq!(ids("filter[status]=not:open", fixed).await?, Vec::<i64>::new());

    assert_eq!(
        error(
            "",
            vec![AllowedFilter::nullable("status").allow([RequestedOperator::GreaterThan])]
        )
        .to_string(),
        "NullableOperatorFilter cannot perform the `gt` operator; it supports is, not."
    );
    Ok(())
}

#[laravel::test(app = create)]
async fn a_relation_filter_matches_related_rows(app: Application) -> laravel::Result<()> {
    let _ = &app;
    seed_posts().await?;
    let comment = || vec![AllowedFilter::relation("comment", Post::comments, "comments.body")];
    assert_eq!(ids("filter[comment]=great", comment()).await?, [1]);
    assert_eq!(ids("filter[comment]=great,ok", comment()).await?, [1, 3]);
    // "Has no comment saying spam", never "has a comment not saying spam": post 3 also says ok.
    assert_eq!(ids("filter[comment]=not:spam", comment()).await?, [1, 2, 4]);
    assert_eq!(ids("filter[comment]=", comment()).await?, [1, 2, 3, 4]);

    let with_sentinel = || vec![AllowedFilter::relation("comment", Post::comments, "comments.body").sentinel("none")];
    assert_eq!(ids("filter[comment]=none", with_sentinel()).await?, [2, 4]);
    assert_eq!(ids("filter[comment]=not:none", with_sentinel()).await?, [1, 3]);
    assert_eq!(ids("filter[comment]=none,great", with_sentinel()).await?, [1, 2, 4]);
    assert_eq!(ids("filter[comment]=not:none,spam", with_sentinel()).await?, [1]);

    let by_id = || vec![AllowedFilter::relation("comment", Post::comments, "comments.id").shape(FilterValueShape::Id)];
    assert_eq!(ids("filter[comment]=abc", by_id()).await?, Vec::<i64>::new());
    assert_eq!(ids("filter[comment]=not:abc", by_id()).await?, [1, 2, 3, 4]);
    let typed_sentinel = vec![
        AllowedFilter::relation("comment", Post::comments, "comments.id")
            .shape(FilterValueShape::Id)
            .sentinel("none"),
    ];
    assert_eq!(ids("filter[comment]=not:none,abc", typed_sentinel).await?, [1, 3]);

    assert_eq!(
        error(
            "",
            vec![AllowedFilter::relation("c", Post::comments, "comments.body").allow([RequestedOperator::Contains])]
        )
        .to_string(),
        "RelationOperatorFilter cannot perform the `contains` operator; it supports is, not."
    );
    Ok(())
}

#[laravel::test(app = create)]
async fn a_json_filter_matches_array_members(app: Application) -> laravel::Result<()> {
    let _ = &app;
    seed_posts().await?;
    let tags = || vec![AllowedFilter::json_contains("tags")];
    assert_eq!(ids("filter[tags]=rust", tags()).await?, [1, 2]);
    assert_eq!(ids("filter[tags]=php,nope", tags()).await?, [1]);
    assert_eq!(ids("filter[tags]=not:rust", tags()).await?, [3, 4]);
    let numbers = || vec![AllowedFilter::json_contains("tags").shape(FilterValueShape::Id)];
    assert_eq!(ids("filter[tags]=1", numbers()).await?, [4]);
    assert_eq!(ids("filter[tags]=not:1", numbers()).await?, [1, 2, 3]);
    assert_eq!(ids("filter[tags]=abc", numbers()).await?, Vec::<i64>::new());
    assert_eq!(ids("filter[tags]=not:abc", numbers()).await?, [1, 2, 3, 4]);
    assert_eq!(
        error(
            "",
            vec![AllowedFilter::json_contains("tags").allow([RequestedOperator::LessThan])]
        )
        .to_string(),
        "JsonContainsOperatorFilter cannot perform the `lt` operator; it supports is, not."
    );
    Ok(())
}

#[laravel::test(app = create)]
async fn the_trashed_filter_toggles_soft_deleted_rows(app: Application) -> laravel::Result<()> {
    let _ = &app;
    seed_posts().await?;
    // As PHP's kept `SoftDeletingScope`: declaring the filter hides trashed rows by default.
    assert_eq!(ids("", vec![AllowedFilter::trashed()]).await?, [1, 2, 3]);
    assert_eq!(
        ids("filter[trashed]=", vec![AllowedFilter::trashed()]).await?,
        [1, 2, 3]
    );
    assert_eq!(
        ids("filter[trashed]=with", vec![AllowedFilter::trashed()]).await?,
        [1, 2, 3, 4]
    );
    assert_eq!(ids("filter[trashed]=only", vec![AllowedFilter::trashed()]).await?, [4]);
    assert_eq!(
        ids("filter[trashed]=nope", vec![AllowedFilter::trashed()]).await?,
        [1, 2, 3]
    );
    Ok(())
}

struct Owner;

impl Filter<Post> for Owner {
    fn apply(&self, query: Builder<Post>, value: &FilterInput, property: &str) -> Builder<Post> {
        assert_eq!(property, "owner");
        query.filter(col("owner_id").eq(value.as_text().and_then(|id| id.parse::<i64>().ok()).unwrap_or(-1)))
    }
}

#[laravel::test(app = create)]
async fn scopes_callbacks_and_custom_filters_run_host_code(app: Application) -> laravel::Result<()> {
    let _ = &app;
    seed_posts().await?;
    let popular = AllowedFilter::scope("popular", |value: &FilterInput| {
        col("views").ge(value.as_text().and_then(|views| views.parse::<i64>().ok()).unwrap_or(0))
    });
    assert_eq!(ids("filter[popular]=10", vec![popular]).await?, [3, 4]);

    let callback = AllowedFilter::callback("titled", |query: Builder<Post>, value: &FilterInput, property: &str| {
        assert_eq!(property, "titled");
        query.filter(col("title").eq(value.as_text().unwrap_or_default().to_owned()))
    });
    assert_eq!(ids("filter[titled]=Gamma ray", vec![callback]).await?, [3]);
    assert_eq!(
        ids("filter[owner]=20", vec![AllowedFilter::custom("owner", Owner)]).await?,
        [3]
    );
    assert_eq!(
        ids(
            "filter[s]=draft",
            vec![AllowedFilter::custom("s", ExactFilter::new()).internal_name("status")]
        )
        .await?,
        [4]
    );
    assert_eq!(
        ids(
            "filter[t]=RAY",
            vec![AllowedFilter::custom("t", PartialFilter::default()).internal_name("title")]
        )
        .await?,
        [3]
    );

    let seen: Arc<Mutex<Vec<FilterScalar>>> = Arc::default();
    let record = |opted: bool| {
        let seen = Arc::clone(&seen);
        let filter = AllowedFilter::callback("flag", move |query: Builder<Post>, value: &FilterInput, _: &str| {
            seen.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .extend(value.items().to_vec());
            query
        });
        if opted { filter.booleans() } else { filter }
    };
    ids("filter[flag]=true", vec![record(false)]).await?;
    ids("filter[flag]=TRUE,0,x", vec![record(true)]).await?;
    let seen = seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    assert_eq!(
        seen,
        [
            FilterScalar::Text("true".to_owned()),
            FilterScalar::Bool(true),
            FilterScalar::Bool(false),
            FilterScalar::Text("x".to_owned()),
        ]
    );
    Ok(())
}

#[laravel::test(app = create)]
async fn a_search_filter_looks_across_columns(app: Application) -> laravel::Result<()> {
    let _ = &app;
    seed_posts().await?;
    let search = || {
        vec![AllowedFilter::search(
            "q",
            ["title", "posts.status"],
            Vec::<String>::new(),
        )]
    };
    assert_eq!(ids("filter[q]=open", search()).await?, [1]);
    assert_eq!(ids("filter[q]=GAMMA", search()).await?, [3]);
    assert_eq!(ids("filter[q]=50%25", search()).await?, [2]);
    assert_eq!(ids("filter[q]=  ", search()).await?, [1, 2, 3, 4]);
    assert_eq!(ids("filter[q]=,", search()).await?, [1, 2, 3, 4]);
    assert_eq!(ids("filter[q]=launch,x", search()).await?, Vec::<i64>::new());
    assert_eq!(ids("filter[q]=not:open", search()).await?, Vec::<i64>::new());

    let mut grouped = search();
    grouped.push(AllowedFilter::exact("views").shape(FilterValueShape::Id));
    assert_eq!(ids("filter[q]=a&filter[views]=100", grouped).await?, [4]);

    let views = vec![AllowedFilter::search("q", ["title", "views", "title"], ["views"])];
    assert_eq!(ids("filter[q]=10", views).await?, [3, 4]);

    let invalid = |filter: AllowedFilter<Post>| match error("", vec![filter]) {
        QueryBuilderError::InvalidFilterDeclaration(declaration) => declaration,
        other => panic!("{other}"),
    };
    assert_eq!(
        invalid(AllowedFilter::search("q", Vec::<String>::new(), Vec::<String>::new())),
        InvalidFilterDeclaration::NoColumns
    );
    assert_eq!(
        invalid(AllowedFilter::search("q", ["lower(title)"], Vec::<String>::new())),
        InvalidFilterDeclaration::NotAColumn("lower(title)".to_owned())
    );
    let not_searched = invalid(AllowedFilter::search("q", ["title"], ["views"]));
    assert_eq!(
        not_searched.to_string(),
        "A search filter lists `views` in `as_text`, but does not search it; its columns are title."
    );
    assert_eq!(
        InvalidFilterDeclaration::NoColumns.to_string(),
        "A search filter needs at least one column to search."
    );
    Ok(())
}

#[test]
fn a_modifier_a_filter_cannot_take_is_a_declaration_error() {
    let refused: Vec<(AllowedFilter<Post>, &str)> = vec![
        (
            AllowedFilter::exact("x").allow([]),
            "an exact filter, which takes no `allow()`",
        ),
        (
            AllowedFilter::partial("x").allow([]),
            "a partial filter, which takes no `allow()`",
        ),
        (
            AllowedFilter::operator("x", FilterOperator::Equal).sentinel("none"),
            "an operator filter, which takes no `sentinel()`",
        ),
        (
            AllowedFilter::nullable("x").partial_by_default(),
            "a nullable filter, which takes no `partial_by_default()`",
        ),
        (
            AllowedFilter::operators("x", []).booleans(),
            "an operators filter, which takes no `booleans()`",
        ),
        (
            AllowedFilter::search("x", ["a"], Vec::<String>::new()).internal_name("y"),
            "a search filter, which takes no `internal_name()`",
        ),
        (
            AllowedFilter::relation("x", Post::comments, "comments.id").internal_name("y"),
            "a relation filter, which takes no `internal_name()`",
        ),
        (
            AllowedFilter::json_contains("x").booleans(),
            "a JSON contains filter, which takes no `booleans()`",
        ),
        (
            AllowedFilter::trashed().shape(FilterValueShape::Id),
            "a trashed filter, which takes no `shape()`",
        ),
        (
            AllowedFilter::scope("x", |_: &FilterInput| col("id").gt(0)).allow([]),
            "a callback, scope or custom filter, which takes no `allow()`",
        ),
        (
            AllowedFilter::begins_with("x").shape(FilterValueShape::Id).allow([]),
            "a partial filter, which takes no `shape()`",
        ),
    ];
    for (filter, message) in refused {
        let name = filter.name().to_owned();
        assert!(format!("{filter:?}").contains("AllowedFilter"));
        let built = QueryBuilder::from_query_string(Post::query(), "")
            .allowed_filters([filter])
            .build();
        match built {
            Err(error) => assert_eq!(
                error.to_string(),
                format!("The `{name}` filter is {message}."),
                "{name}"
            ),
            Ok(_) => panic!("{message} built"),
        }
    }
}

#[laravel::test(app = create)]
async fn a_search_honours_the_builder_s_own_settings(app: Application) -> laravel::Result<()> {
    let _ = &app;
    seed_posts().await?;
    // The app caps values at 255; the builder's own settings allow 1000, so a 300-character
    // phrase is searched whole and matches nothing (it is longer than every title).
    let long = format!("Alpha{}", "x".repeat(295));
    let config = QueryBuilderConfig {
        max_value_length: 1000,
        ..QueryBuilderConfig::default()
    };
    let built = QueryBuilder::from_query_string(Post::query(), format!("filter[q]={long}"))
        .with_config(config)
        .allowed_filters([AllowedFilter::search("q", ["title"], Vec::<String>::new())])
        .build()?;
    let sql = format!("{:?}", built.to_sql()?);
    assert!(sql.contains(&long), "{sql}");
    Ok(())
}

#[laravel::test(app = create)]
async fn typed_columns_compare_with_their_shape_on_every_engine(app: Application) -> laravel::Result<()> {
    let _ = &app;
    seed_posts().await?;
    let deleted = |shape: FilterValueShape| {
        vec![
            AllowedFilter::operator("deleted", FilterOperator::GreaterThanOrEqual)
                .internal_name("deleted_at")
                .shape(shape),
        ]
    };
    let timestamp = FilterValueShape::Timestamp;
    assert_eq!(ids("filter[deleted]=2000-01-01", deleted(timestamp)).await?, [4]);
    assert_eq!(
        ids("filter[deleted]=2000-01-01 10:30:00", deleted(timestamp)).await?,
        [4]
    );
    assert_eq!(
        ids("filter[deleted]=2000-01-01T10:30:00%2B02:00", deleted(timestamp)).await?,
        [4]
    );
    assert_eq!(
        ids("filter[deleted]=2999-01-01T00:00:00Z", deleted(timestamp)).await?,
        Vec::<i64>::new()
    );
    assert_eq!(
        ids("filter[deleted]=garbage", deleted(timestamp)).await?,
        Vec::<i64>::new()
    );

    let published = |operator| {
        vec![
            AllowedFilter::operator("published", operator)
                .internal_name("published_on")
                .shape(FilterValueShape::Date),
        ]
    };
    assert_eq!(
        ids("filter[published]=2024-03-01", published(FilterOperator::GreaterThan)).await?,
        [2]
    );
    assert_eq!(
        ids("filter[published]=2024-01-15", published(FilterOperator::Equal)).await?,
        [1]
    );
    assert_eq!(
        ids("filter[published]=2024-02-30", published(FilterOperator::Equal)).await?,
        Vec::<i64>::new()
    );
    assert_eq!(
        ids("filter[published]=2024-1-15", published(FilterOperator::Equal)).await?,
        Vec::<i64>::new()
    );

    let views = |operator| vec![AllowedFilter::operator("views", operator).shape(FilterValueShape::Number)];
    assert_eq!(
        ids("filter[views]=5.5", views(FilterOperator::GreaterThan)).await?,
        [3, 4]
    );
    assert_eq!(
        ids("filter[views]=-1", views(FilterOperator::GreaterThan)).await?,
        [1, 2, 3, 4]
    );
    assert_eq!(
        ids("filter[views]=1e3", views(FilterOperator::GreaterThan)).await?,
        Vec::<i64>::new()
    );
    let client = vec![
        AllowedFilter::operators("views", [RequestedOperator::GreaterThanOrEqual]).shape(FilterValueShape::Number),
    ];
    assert_eq!(ids("filter[views]=gte:10", client).await?, [3, 4]);
    Ok(())
}

#[laravel::test(app = create)]
async fn the_trashed_filter_qualifies_the_model_s_column(app: Application) -> laravel::Result<()> {
    let _ = &app;
    seed_posts().await?;
    laravel::db::default_connection()?
        .schema()
        .create("archives", |table| {
            table.big_integer("post_id");
            table.timestamp("deleted_at").nullable();
        })
        .await?;
    laravel::db::table("archives")
        .insert(laravel::db::values! { post_id: 1_i64 })
        .await?;
    for query in ["", "filter[trashed]=only", "filter[trashed]=with"] {
        let built = QueryBuilder::from_query_string(
            Post::query().join(
                "archives",
                laravel::db::col("archives.post_id").eq(laravel::db::col("posts.id")),
            ),
            query,
        )
        .allowed_filters(vec![AllowedFilter::trashed()])
        .build()?;
        // Both tables have `deleted_at`: an unqualified column is ambiguous.
        built.pluck(Post::id).await?;
    }
    let sql = QueryBuilder::from_query_string(Post::query(), "filter[trashed]=only")
        .allowed_filters(vec![AllowedFilter::trashed()])
        .build()?
        .to_sql()?
        .text()
        .replace(['`', '"'], "");
    assert!(sql.contains("posts.deleted_at is not null"), "{sql}");
    Ok(())
}
