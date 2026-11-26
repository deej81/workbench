// Both callers build the same struct, differing only in its kind, so a
// method taking the kind would do.

fn line_before(&mut self, buf: &[u8], range: Range<usize>, offset: u64) -> Result<bool, Error> {
    let keepgoing = self.sink.context(
        &self.searcher,
        &Context {
            bytes: &buf[range],
            kind: ContextKind::Before,
            absolute_byte_offset: offset,
            line_number: self.line_number,
        },
    )?;
    Ok(keepgoing)
}
