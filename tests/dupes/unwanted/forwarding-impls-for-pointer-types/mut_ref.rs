// A trait implemented for `&mut S` and `Box<S>` by forwarding each method,
// so either can be passed where a sink is expected. This is the usual way to
// do it in Rust.

impl<'a, S: Sink> Sink for &'a mut S {
    type Error = S::Error;

    fn matched(&mut self, searcher: &Searcher, mat: &Match<'_>) -> Result<bool, S::Error> {
        (**self).matched(searcher, mat)
    }

    fn context(&mut self, searcher: &Searcher, context: &Context<'_>) -> Result<bool, S::Error> {
        (**self).context(searcher, context)
    }

    fn finish(&mut self, searcher: &Searcher) -> Result<(), S::Error> {
        (**self).finish(searcher)
    }
}
