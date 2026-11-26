pub(crate) async fn by_customer(pool: &SqlitePool, customer_id: i64) -> anyhow::Result<Option<Order>> {
    Ok(sqlx::query_as(select_orders!("WHERE o.customer_id = ?"))
        .bind(customer_id)
        .fetch_optional(pool)
        .await?)
}
