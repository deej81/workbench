// Two lookup tables share a shape because three-way mappings look alike, but
// adding a refund state wouldn't touch the payment table.

fn payment_badge(order: &Order) -> Option<(Status, &'static str)> {
    order.payment.map(|payment| match payment {
        PaymentState::Paid => (Status::Done, "paid"),
        PaymentState::Failed => (Status::Failed, "payment failed"),
        PaymentState::Pending => (Status::Busy, "awaiting payment"),
    })
}
