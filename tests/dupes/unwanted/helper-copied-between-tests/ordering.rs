#[test]
fn loyalty_applies_before_seasonal_rates() {
    use pricing::{LOYAL, SEASONAL};
    let rates = |pairs: &[(&str, f64)]| -> Rates {
        pairs.iter().map(|&(k, p)| (k.to_owned(), p)).collect()
    };
    let steps = vec![Step::Loyal, Step::Seasonal, Step::Total];
}
