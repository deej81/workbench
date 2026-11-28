//! What a review of a coupling finding is about, and what lapses it.

use super::Pair;
use crate::tools::reviewed::{Field, Review, Reviewed};

const TOOL: &str = "coupling";

/// Coupling is reviewed to the nearest quarter. With a handful of commits
/// each, one more commit moves it by a tenth or more, which shouldn't lapse a
/// review, but going from half the time to nearly always should.
const BUCKET_PERCENT: usize = 25;

/// A pair is about its two files, or its file and directory, whichever of the
/// directory's files changed with it, and lapses when how coupled they are
/// moves to another bucket.
pub(super) fn add_review(pair: &mut Pair) {
    let [a, b] = pair
        .paths
        .each_ref()
        .map(|path| path.to_string_lossy().into_owned());
    let key = if pair.siblings.is_empty() {
        vec![("files", Field::Many(vec![a, b]))]
    } else {
        vec![("file", Field::One(a)), ("directory", Field::One(b))]
    };
    let bucket = (pair.percent() + BUCKET_PERCENT / 2) / BUCKET_PERCENT * BUCKET_PERCENT;
    pair.review = Review::new(TOOL, key, &bucket.to_string());
}

pub fn reviews(pairs: &[Pair]) -> impl Iterator<Item = &Review> {
    pairs.iter().map(|pair| &pair.review)
}

/// Leaves out what's been reviewed and hasn't changed since.
pub fn drop_reviewed(pairs: &mut Vec<Pair>, reviewed: &Reviewed) {
    pairs.retain_mut(|pair| reviewed.keep(&mut pair.review));
}
