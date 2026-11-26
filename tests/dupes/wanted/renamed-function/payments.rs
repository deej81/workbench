// The same stand-in under two names, in two test modules.

/// A stand-in for the payments API that always replies `status`, `body`.
async fn fake_payments(status: StatusCode, body: &'static str) -> String {
    fake(Router::new().route("/", post(move || async move { (status, body) }))).await
}
