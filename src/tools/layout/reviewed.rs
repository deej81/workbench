//! What a review of a layout finding is about, and what lapses it.

use std::io;
use std::path::Path;

use super::Group;
use crate::tools::reviewed::{Field, Review};
use crate::tools::Findings;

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

impl Findings for Vec<Group> {
    const NAME: &'static str = TOOL;

    fn find(root: &Path) -> io::Result<Self> {
        super::find(root)
    }

    fn reviews(&self) -> impl Iterator<Item = &Review> {
        self.iter().flat_map(|group| {
            let gaps = group.gaps.iter().map(|gap| &gap.review);
            gaps.chain(group.scattered.iter().map(|scattered| &scattered.review))
        })
    }

    /// Keeps every group, as how many there are is reported too.
    fn retain(&mut self, mut keep: impl FnMut(&mut Review, Option<&str>) -> bool) {
        for group in self {
            group.gaps.retain_mut(|gap| keep(&mut gap.review, None));
            group
                .scattered
                .retain_mut(|scattered| keep(&mut scattered.review, None));
        }
    }
}
