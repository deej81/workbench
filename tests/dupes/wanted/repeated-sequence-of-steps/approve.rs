// Each action repeats the same steps after changing the order: reload it, get
// a client and leave a note.

impl Orders {
    pub(crate) async fn approve(&self, id: i64, by: &str) -> anyhow::Result<bool> {
        if !store::approve(&self.pool, id, by).await? {
            return Ok(false);
        }
        let order = self.reload(id).await?;
        let client = self.shop.client(&order.store).await?;
        let note = format!("{by} approved the order.");
        self.update_thread(&client, &order, Some(&note)).await;
        Ok(true)
    }
}
