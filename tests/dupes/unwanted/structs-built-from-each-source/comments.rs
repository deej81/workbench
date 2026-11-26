fn commented(comments: &[CommentDoc]) -> Vec<Trigger> {
    let commented = comments.iter().map(|c| Trigger {
        event: Event::Comment,
        github_id: c.id,
        number: c.number,
        actor: c.author.clone(),
        happened_at: c.created_at,
    });
    commented.collect()
}
