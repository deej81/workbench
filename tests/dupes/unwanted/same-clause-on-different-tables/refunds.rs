pub(crate) async fn by_id(pool: &SqlitePool, id: i64) -> anyhow::Result<Option<Refund>> {
    Ok(sqlx::query_as(select_refunds!("WHERE o.id = ?"))
        .bind(id)
        .fetch_optional(pool)
        .await?)
}
