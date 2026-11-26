// Each option is declared as its own trait impl, mostly names and docs with
// a one-line update. Merging them would hide the docs behind a macro.

impl Flag for GiftWrap {
    fn is_switch(&self) -> bool {
        true
    }
    fn name_long(&self) -> &'static str {
        "gift-wrap"
    }
    fn name_negated(&self) -> Option<&'static str> {
        Some("no-gift-wrap")
    }
    fn doc_category(&self) -> Category {
        Category::Delivery
    }
    fn doc_short(&self) -> &'static str {
        r"Wrap each item as a gift."
    }

    fn update(&self, v: FlagValue, args: &mut Options) -> anyhow::Result<()> {
        args.gift_wrap = v.unwrap_switch();
        Ok(())
    }
}
