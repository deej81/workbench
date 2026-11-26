impl Orders {
    pub(crate) async fn reschedule(
        &self,
        id: i64,
        date: &str,
        by: &str,
    ) -> anyhow::Result<bool> {
        if !store::reschedule(&self.pool, id, date).await? {
            return Ok(false);
        }
        let order = self.reload(id).await?;
        let client = self.shop.client(&order.store).await?;
        let note = format!("{by} moved the delivery to {date}.");
        self.update_thread(&client, &order, Some(&note)).await;
        Ok(true)
    }
}
