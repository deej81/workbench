// Two methods that differ only in which number they read and what they log,
// so one method taking those would do.

impl Orders {
    async fn close_invoice(&self, client: &ShopClient, order: &Order, reason: &str) {
        if let Some(number) = order.invoice_number.and_then(|n| u64::try_from(n).ok()) {
            logged(
                client.close(number, reason).await,
                order.id,
                "closing the invoice",
            );
        }
    }
}
