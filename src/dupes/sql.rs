// Each statement needs its second keyword too, so prose like "Update branch"
// and Elixir atoms like `:delete_all` aren't taken for queries.
pub(super) fn is_sql(text: &str) -> bool {
    if is_sql_clause(text) {
        return true;
    }
    let words: Vec<String> = text
        .split(|c: char| !c.is_ascii_alphabetic())
        .map(str::to_ascii_lowercase)
        .collect();
    let has = |word: &str| words.iter().any(|w| w == word);
    [
        ("select", "from"),
        ("insert", "into"),
        ("update", "set"),
        ("delete", "from"),
    ]
    .iter()
    .any(|(verb, clause)| has(verb) && has(clause))
}

// Query builders and macros like `select_agents!("WHERE a.id = ?")` take only
// the clauses that differ. The keyword must be uppercase, so prose starting
// "Where" isn't taken for one.
fn is_sql_clause(text: &str) -> bool {
    let text = text.trim_start_matches(|c: char| !c.is_ascii_alphabetic());
    [
        "WHERE ",
        "JOIN ",
        "LEFT JOIN ",
        "INNER JOIN ",
        "ORDER BY ",
        "GROUP BY ",
    ]
    .iter()
    .any(|clause| text.starts_with(clause))
}
