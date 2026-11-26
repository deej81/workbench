// Each language is a name and some extensions. The trait gives every
// implementation this shape, so the files share nothing that would change
// together.

use super::Language;

pub struct Css;

impl Language for Css {
    fn name(&self) -> &'static str {
        "CSS"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["css", "scss"]
    }
}
