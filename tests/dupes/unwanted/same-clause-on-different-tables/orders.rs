// The same WHERE clause, but each macro selects from its own table, so these
// run different queries.

pub(crate) async fn by_id(pool: &SqlitePool, id: i64) -> anyhow::Result<Option<Order>> {
    Ok(sqlx::query_as(select_orders!("WHERE o.id = ?"))
        .bind(id)
        .fetch_optional(pool)
        .await?)
}
