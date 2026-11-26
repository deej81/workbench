fn refund_badge(order: &Order) -> Option<(Status, &'static str)> {
    order.refund.map(|refund| match refund {
        RefundState::Issued => (Status::Done, "refunded"),
        RefundState::Requested => (Status::NeedsYou, "refund requested"),
        RefundState::Declined => (Status::Other, "refund declined"),
    })
}
