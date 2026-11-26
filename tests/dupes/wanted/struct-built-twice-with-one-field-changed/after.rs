fn line_after(&mut self, buf: &[u8], range: Range<usize>, offset: u64) -> Result<bool, Error> {
    let keepgoing = self.sink.context(
        &self.searcher,
        &Context {
            bytes: &buf[range],
            kind: ContextKind::After,
            absolute_byte_offset: offset,
            line_number: self.line_number,
        },
    )?;
    Ok(keepgoing)
}
