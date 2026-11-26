// Each method repeats the match, which is the usual way to get static
// dispatch over an enum, likely for speed. But the first two arms also repeat
// what to match against, the path's bytes or a non-empty file name, and that
// knowledge would need the same edit in every method.

impl MatchStrategy {
    fn is_match(&self, candidate: &Candidate<'_>) -> bool {
        use self::MatchStrategy::*;
        match *self {
            Exact(ref s) => s.is_match(candidate.path.as_bytes()),
            FileName(ref s) => {
                !candidate.file_name.is_empty()
                    && s.is_match(candidate.file_name.as_bytes())
            }
            Extension(ref s) => s.is_match(candidate),
            Prefix(ref s) => s.is_match(candidate),
            Suffix(ref s) => s.is_match(candidate),
            Pattern(ref s) => s.is_match(candidate),
        }
    }
}
