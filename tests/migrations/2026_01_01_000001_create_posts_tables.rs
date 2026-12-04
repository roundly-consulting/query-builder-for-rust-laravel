use laravel::db::AnyTransaction;

/// A host's list endpoint: posts and their comments.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("posts", |table| {
            table.id();
            table.string("title");
            table.string("status").nullable();
            table.big_integer("views").default(0);
            table.boolean("active").default(true);
            table.big_integer("owner_id").nullable();
            table.uuid("ref").nullable();
            table.json("tags").nullable();
            table.timestamp("deleted_at").nullable();
            table.date("published_on").nullable();
        })
        .await?;
    tx.schema()
        .create("comments", |table| {
            table.id();
            table.big_integer("post_id");
            table.string("body");
        })
        .await
}
