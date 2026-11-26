/// A stand-in for the mailer that always replies `status`, `body`.
async fn fake_mailer(status: StatusCode, body: &'static str) -> String {
    fake(Router::new().route("/", post(move || async move { (status, body) }))).await
}
