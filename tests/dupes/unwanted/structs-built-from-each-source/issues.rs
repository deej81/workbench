// Each source's fields are copied into the struct as they are, and the
// compiler makes both set every field, so there's no logic to drift apart.

fn opened(issues: &[IssueDoc]) -> Vec<Trigger> {
    let opened = issues.iter().map(|i| Trigger {
        event: Event::Opened,
        github_id: i.id,
        number: i.number,
        actor: i.author.clone(),
        happened_at: i.created_at,
    });
    opened.collect()
}
