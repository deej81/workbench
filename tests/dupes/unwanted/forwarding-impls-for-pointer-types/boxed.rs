impl<S: Sink + ?Sized> Sink for Box<S> {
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
