use std::io;
use std::path::Path;

use reviewed::Review;

pub mod coupling;
pub mod dupes;
// Nothing generates embeddings yet.
#[allow(dead_code)]
pub mod embeddings;
pub mod layout;
pub mod reviewed;

/// Every finding the tools' own commands list, as reviews match them.
pub fn reviews(root: &Path) -> io::Result<Vec<Review>> {
    let dupes = dupes::find(root)?;
    let layout = layout::find(root)?;
    let coupling = coupling::find(root)?;
    Ok(dupes
        .reviews()
        .chain(layout::reviews(&layout))
        .chain(coupling::reviews(&coupling))
        .cloned()
        .collect())
}
