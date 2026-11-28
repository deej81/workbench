//! What a review of a layout finding is about, and what lapses it.

use super::Group;
use crate::tools::reviewed::{Field, Review, Reviewed};

const TOOL: &str = "layout";

/// A gap is about the siblings and the role, and lapses when which of them
/// lack it changes. A scattered kind lapses when where each keeps it does.
pub(super) fn add_reviews(group: &mut Group) {
    let siblings = Field::Many(group.siblings.clone());
    for gap in &mut group.gaps {
        let key = vec![
            ("siblings", siblings.clone()),
            ("gap", Field::One(gap.role.clone())),
        ];
        gap.review = Review::new(TOOL, key, &gap.missing.join("\n"));
    }
    for scattered in &mut group.scattered {
        let key = vec![
            ("siblings", siblings.clone()),
            ("scattered", Field::One(scattered.kind.clone())),
        ];
        let places: Vec<String> = scattered
            .places
            .iter()
            .map(|(role, having)| format!("{role} {}", having.join(" ")))
            .collect();
        scattered.review = Review::new(TOOL, key, &places.join("\n"));
    }
}

pub fn reviews(groups: &[Group]) -> impl Iterator<Item = &Review> {
    groups.iter().flat_map(|group| {
        let gaps = group.gaps.iter().map(|gap| &gap.review);
        gaps.chain(group.scattered.iter().map(|scattered| &scattered.review))
    })
}

/// Leaves out what's been reviewed and hasn't changed since, keeping every
/// group, as how many there are is reported too.
pub fn drop_reviewed(groups: &mut [Group], reviewed: &Reviewed) {
    for group in groups {
        group.gaps.retain_mut(|gap| reviewed.keep(&mut gap.review));
        group
            .scattered
            .retain_mut(|scattered| reviewed.keep(&mut scattered.review));
    }
}
