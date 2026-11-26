impl Flag for Express {
    fn is_switch(&self) -> bool {
        true
    }
    fn name_long(&self) -> &'static str {
        "express"
    }
    fn name_negated(&self) -> Option<&'static str> {
        Some("no-express")
    }
    fn doc_category(&self) -> Category {
        Category::Delivery
    }
    fn doc_short(&self) -> &'static str {
        r"Ship by the fastest service."
    }

    fn update(&self, v: FlagValue, args: &mut Options) -> anyhow::Result<()> {
        args.express = v.unwrap_switch();
        Ok(())
    }
}
