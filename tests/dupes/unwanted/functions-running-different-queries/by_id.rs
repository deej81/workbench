// Each function is the usual one-liner for fetching orders by something. What
// they do is their query, and merging them would hide it from the call sites.

pub(crate) async fn by_id(pool: &SqlitePool, id: i64) -> anyhow::Result<Option<Order>> {
    Ok(sqlx::query_as(select_orders!("WHERE o.id = ?"))
        .bind(id)
        .fetch_optional(pool)
        .await?)
}
