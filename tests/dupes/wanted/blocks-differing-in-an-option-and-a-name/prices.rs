fn price_list(&self, dir: &Path, errs: &mut Errors) -> List {
    let prices = if !self.inner.opts.prices
        || !self.lists.is_none_or(|l| l.has_prices)
    {
        List::empty()
    } else {
        let (list, err) = load_list(
            dir,
            dir,
            &["prices.csv"],
            self.inner.opts.case_insensitive,
        );
        errs.maybe_push(err);
        list
    };
    prices
}
