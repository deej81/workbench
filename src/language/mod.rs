mod css;
mod elixir;
mod javascript;
mod markdown;
mod rust;
mod shell;
mod typescript;

use std::path::Path;

/// A strategy for analysing one language. Language-specific behaviour, such as
/// parsing or collecting compiler warnings, is added here as methods.
pub trait Language: Sync {
    fn name(&self) -> &'static str;
    fn extensions(&self) -> &'static [&'static str];
}

pub static ALL: &[&dyn Language] = &[
    &rust::Rust,
    &typescript::TypeScript,
    &javascript::JavaScript,
    &elixir::Elixir,
    &css::Css,
    &shell::Shell,
    &markdown::Markdown,
];

pub fn for_path(path: &Path) -> Option<&'static dyn Language> {
    let ext = path.extension()?.to_str()?;
    ALL.iter()
        .copied()
        .find(|lang| lang.extensions().contains(&ext))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name_for(path: &str) -> Option<&'static str> {
        for_path(Path::new(path)).map(|lang| lang.name())
    }

    #[test]
    fn matches_by_extension() {
        assert_eq!(name_for("src/main.rs"), Some("Rust"));
        assert_eq!(name_for("web/app.tsx"), Some("TypeScript"));
        assert_eq!(name_for("lib/app.ex"), Some("Elixir"));
        assert_eq!(name_for("mix.exs"), Some("Elixir"));
    }

    #[test]
    fn every_language_has_a_fixture() {
        let fixtures = include_str!("../../fixtures.txt");
        for lang in ALL {
            assert!(
                fixtures
                    .lines()
                    .filter_map(|line| line.split_whitespace().nth(1))
                    .any(|langs| langs.split(',').any(|name| name == lang.name())),
                "{} has no fixture repo in fixtures.txt",
                lang.name()
            );
        }
    }

    #[test]
    fn unknown_files_have_no_language() {
        assert_eq!(name_for("notes.txt"), None);
        assert_eq!(name_for("Makefile"), None);
    }
}
