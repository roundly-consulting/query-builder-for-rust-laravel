use laravel::db::AnyTransaction;

/// The seeded table of the shared `filter-sql-cases.json` contract: the fixture's `columns`, as
/// `tests/goldens.rs` checks.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("parity_items", |table| {
            table.big_integer("id");
            table.string("status");
            table.string("title");
            table.string("note").nullable();
            table.big_integer("views");
            table.boolean("active");
            table.uuid("ref").nullable();
            table.big_integer("owner_id").nullable();
        })
        .await
}
