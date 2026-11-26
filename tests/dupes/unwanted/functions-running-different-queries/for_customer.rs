pub(crate) async fn for_customer(pool: &SqlitePool, customer_id: i64) -> anyhow::Result<Vec<Order>> {
    Ok(sqlx::query_as(select_orders!(
        "WHERE o.customer_id = ? ORDER BY o.placed_at DESC, o.id"
    ))
    .bind(customer_id)
    .fetch_all(pool)
    .await?)
}
