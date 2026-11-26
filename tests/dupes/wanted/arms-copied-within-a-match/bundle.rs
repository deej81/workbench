// Two arms of one match share their body, so a helper could build either.

fn strip(item: Item, tax: u8) -> Result<Item, Error> {
    Ok(match item.kind {
        Kind::Bundle(items) => {
            let items = items
                .into_iter()
                .map(|e| strip(e, tax))
                .collect::<Result<Vec<Item>, Error>>()?;
            Item::bundle(items)
        }
        Kind::Single(x) => Item::single(x),
    })
}
