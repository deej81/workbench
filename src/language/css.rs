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
