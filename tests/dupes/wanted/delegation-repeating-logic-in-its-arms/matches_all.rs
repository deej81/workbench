impl MatchStrategy {
    fn matches_all(&self, candidate: &Candidate<'_>) -> bool {
        use self::MatchStrategy::*;
        match *self {
            Exact(ref s) => s.matches_all(candidate.path.as_bytes()),
            FileName(ref s) => {
                !candidate.file_name.is_empty()
                    && s.matches_all(candidate.file_name.as_bytes())
            }
            Extension(ref s) => s.matches_all(candidate),
            Prefix(ref s) => s.matches_all(candidate),
            Suffix(ref s) => s.matches_all(candidate),
            Pattern(ref s) => s.matches_all(candidate),
        }
    }
}
