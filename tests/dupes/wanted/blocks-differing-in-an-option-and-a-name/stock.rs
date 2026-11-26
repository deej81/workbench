// The same block builds each list, differing in one option and one file
// name, so a helper taking those would do.

fn stock_list(&self, dir: &Path, errs: &mut Errors) -> List {
    let stock = if !self.inner.opts.stock
        || !self.lists.is_none_or(|l| l.has_stock)
    {
        List::empty()
    } else {
        let (list, err) = load_list(
            dir,
            dir,
            &["stock.csv"],
            self.inner.opts.case_insensitive,
        );
        errs.maybe_push(err);
        list
    };
    stock
}
