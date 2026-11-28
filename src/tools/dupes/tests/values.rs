use super::*;
use crate::tools::dupes::sql::is_sql;

#[test]
fn different_sql_queries_are_not_copies() {
    let query = r#"async fn set_dir(pool: &Pool, id: i64, dir: &str) -> Result<()> {
    sqlx::query("UPDATE agents SET work_dir = ? WHERE id = ?")
        .bind(dir)
        .bind(id)
        .bind(1)
        .execute(pool)
        .await?;
    Ok(())
}
"#;
    let other = query.replace("UPDATE agents SET work_dir", "DELETE FROM pairing WHERE");
    let reformatted = query.replace("SET work_dir", "SET\n        work_dir");
    assert!(find_in(&[("a.rs", query), ("b.rs", &other)]).is_empty());
    assert_eq!(find_in(&[("a.rs", query), ("b.rs", &reformatted)]).len(), 1);
}

#[test]
fn data_with_different_values_is_not_a_copy() {
    let entry = r#"const REPLY: Question = Question {
    key: "reply",
    applies: always,
    instructions: "Does the new event need a reply from gizmo on GitHub now?",
    yes: "Someone asked a question or reported a problem that deserves an answer",
    no: "No reply is needed: people are talking among themselves",
    column: "Reply",
    stat: "Would reply",
    yes_label: "reply",
    no_label: "no reply",
    badge: "badge-warning",
    text: "text-warning",
};
"#;
    let other = entry
        .replace("REPLY", "DISPATCH")
        .replace("reply", "dispatch")
        .replace(
            "Does the new event",
            "Should an agent be dispatched for this issue",
        )
        .replace("warning", "secondary");
    assert!(find_in(&[("a.rs", entry), ("b.rs", &other)]).is_empty());
    assert_eq!(find_in(&[("a.rs", entry), ("b.rs", entry)]).len(), 1);
}
#[test]
fn only_statements_are_sql() {
    assert!(is_sql("\"SELECT * FROM agents\""));
    assert!(is_sql("`delete from pairing where id = ${id}`"));
    assert!(!is_sql("\"Update branch\""));
    assert!(!is_sql("on_delete:"));
    assert!(!is_sql(":delete_all"));
}

#[test]
fn clauses_passed_to_a_query_builder_are_sql() {
    assert!(is_sql("\"WHERE a.id = ?\""));
    assert!(is_sql("\"ORDER BY a.triage_id DESC, a.id\""));
    assert!(!is_sql("\"Where should this go?\""));
    assert!(!is_sql("\"JOINED\""));
}
