// A helper closure copied into each test. Test code is skipped, because
// tests are often written out in full on purpose.

#[test]
fn bulk_orders_get_a_discount() {
    use crate::pricing::{BULK, LOYAL, SEASONAL};
    let rates = |pairs: &[(&str, f64)]| -> Rates {
        pairs.iter().map(|&(k, p)| (k.to_owned(), p)).collect()
    };
    let bulk = rates(&[(BULK, 0.1), (SEASONAL, 0.6)]);
}
