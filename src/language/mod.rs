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

    /// The tree-sitter grammar for this file, if the language has one.
    fn grammar(&self, _path: &Path) -> Option<tree_sitter::Language> {
        None
    }

    /// Node kinds that name things. Duplicate detection ignores their text.
    fn identifiers(&self) -> &'static [&'static str] {
        &[]
    }

    /// Node kinds holding values. Duplicate detection ignores their contents.
    fn literals(&self) -> &'static [&'static str] {
        &[]
    }

    /// Identifiers that act as keywords, so their text is part of the structure.
    fn keywords(&self) -> &'static [&'static str] {
        &[]
    }

    /// Where values are matched against patterns, as a node kind and the field
    /// holding its pattern. Duplicate detection compares the names and values
    /// in patterns.
    fn patterns(&self) -> &'static [(&'static str, &'static str)] {
        &[]
    }

    /// Directories holding tests by convention, like `tests`.
    fn test_dirs(&self) -> &'static [&'static str] {
        &[]
    }

    /// Parts of a file name marking it as a test by convention, like `.test.`.
    fn test_names(&self) -> &'static [&'static str] {
        &[]
    }

    /// Whether `node` is test code inside a file that isn't otherwise a test.
    fn is_test_item(&self, _node: tree_sitter::Node, _source: &[u8]) -> bool {
        false
    }

    fn is_test_file(&self, path: &Path) -> bool {
        let in_test_dir = path.parent().is_some_and(|dir| {
            dir.components().any(|part| {
                self.test_dirs()
                    .iter()
                    .any(|test| part.as_os_str() == *test)
            })
        });
        let named_test = path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| self.test_names().iter().any(|test| name.contains(test)));
        in_test_dir || named_test
    }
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
