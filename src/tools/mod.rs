use std::io;
use std::path::Path;

use reviewed::{Record, Review, Reviewed};

pub mod coupling;
pub mod dupes;
// Nothing generates embeddings yet.
#[allow(dead_code)]
pub mod embeddings;
pub mod layout;
pub mod reviewed;

/// A tool's findings, as reviews see them, so every tool is reviewed alike.
pub trait Findings: Default + Sized {
    /// The tool's name in the config and in reviews.
    const NAME: &'static str;

    /// Every finding in the working tree.
    fn find(root: &Path) -> io::Result<Self>;

    fn reviews(&self) -> impl Iterator<Item = &Review>;

    /// Keeps the findings `keep` picks, given each one's review and, where the
    /// tool brings a reviewed finding back anyway, why.
    fn retain(&mut self, keep: impl FnMut(&mut Review, Option<&str>) -> bool);

    /// Reads what `retain` needs to bring reviewed findings back, for those
    /// whose review `reviewed` picks.
    fn read_back(&mut self, _root: &Path, _reviewed: impl Fn(&Review) -> bool) -> io::Result<()> {
        Ok(())
    }
}

/// Leaves out what's been reviewed and hasn't changed since, unless the tool
/// brings it back.
pub fn drop_reviewed(
    root: &Path,
    found: &mut impl Findings,
    reviewed: &Reviewed,
) -> io::Result<()> {
    found.read_back(root, |review| reviewed.unchanged(review).is_some())?;
    found.retain(|review, back| reviewed.keep(review, back));
    Ok(())
}

/// What a tool's own command lists: its findings less those reviewed.
pub fn current<F: Findings>(root: &Path) -> io::Result<F> {
    let mut found = F::find(root)?;
    drop_reviewed(root, &mut found, &Reviewed::load(root)?)?;
    Ok(found)
}

/// What each tool that ran found, less what's been reviewed.
#[derive(Default)]
pub struct All {
    pub dupes: dupes::Found,
    pub layout: Vec<layout::Group>,
    pub coupling: Vec<coupling::Pair>,
    /// Every finding before reviewed ones were left out.
    pub reviews: Vec<Review>,
    /// Reviews of the tools that ran that match none of their findings.
    pub stale: Vec<Record>,
}

/// Runs each tool `runs` picks by name, leaving the others empty.
pub fn all(root: &Path, runs: impl Fn(&str) -> io::Result<bool>) -> io::Result<All> {
    let reviewed = Reviewed::load(root)?;
    let mut ran = Vec::new();
    let mut all = All::default();
    all.dupes = run(root, &reviewed, &runs, &mut ran, &mut all.reviews)?;
    all.layout = run(root, &reviewed, &runs, &mut ran, &mut all.reviews)?;
    all.coupling = run(root, &reviewed, &runs, &mut ran, &mut all.reviews)?;
    all.stale = reviewed.stale(&ran, &all.reviews);
    Ok(all)
}

fn run<F: Findings>(
    root: &Path,
    reviewed: &Reviewed,
    runs: impl Fn(&str) -> io::Result<bool>,
    ran: &mut Vec<&'static str>,
    reviews: &mut Vec<Review>,
) -> io::Result<F> {
    if !runs(F::NAME)? {
        return Ok(F::default());
    }
    let mut found = F::find(root)?;
    ran.push(F::NAME);
    reviews.extend(found.reviews().cloned());
    drop_reviewed(root, &mut found, reviewed)?;
    Ok(found)
}
