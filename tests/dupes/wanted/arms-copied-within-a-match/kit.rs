fn strip_kit(item: Item, tax: u8) -> Result<Item, Error> {
    Ok(match item.kind {
        Kind::Kit(items) => {
            let items = items
                .into_iter()
                .map(|e| strip(e, tax))
                .collect::<Result<Vec<Item>, Error>>()?;
            Item::kit(items)
        }
        _ => item,
    })
}
