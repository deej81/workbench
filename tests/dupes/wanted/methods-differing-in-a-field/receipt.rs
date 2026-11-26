impl Orders {
    async fn close_receipt(&self, client: &ShopClient, order: &Order, reason: &str) {
        if let Some(number) = order.receipt_number.and_then(|n| u64::try_from(n).ok()) {
            logged(
                client.close(number, reason).await,
                order.id,
                "closing the receipt",
            );
        }
    }
}
