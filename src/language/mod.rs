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

    /// False for docs and stylesheets, which change often by design rather
    /// than because they're hard to work with.
    fn is_code(&self) -> bool {
        true
    }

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

    /// For languages that write a function as several clauses, like Elixir's
    /// `def`s, the name of the function `node` is a clause of and the
    /// parameters in its head, if it has any. Clauses in a row with the same
    /// name are compared as one function.
    fn clause<'t>(
        &self,
        _node: tree_sitter::Node<'t>,
        _source: &'t [u8],
    ) -> Option<(&'t str, Option<tree_sitter::Node<'t>>)> {
        None
    }

    /// Whether `node` builds a struct only from `params`, read or copied as
    /// they are, like `Trigger { id: i.id, actor: i.author.clone() }`.
    fn builds_from(&self, _node: tree_sitter::Node, _source: &[u8], _params: &[&str]) -> bool {
        false
    }

    /// Whether `node` is a clause choosing which rows a query reads, like
    /// Ecto's `join:` or `where:`.
    fn filters_rows(&self, _node: tree_sitter::Node, _source: &[u8]) -> bool {
        false
    }

    /// Whether `node` defines a function, for measuring function length.
    fn is_function(&self, _node: tree_sitter::Node, _source: &[u8]) -> bool {
        false
    }

    /// The name of the function `node` defines, if it has one.
    fn function_name<'t>(&self, node: tree_sitter::Node<'t>, source: &'t [u8]) -> Option<&'t str> {
        node.child_by_field_name("name")?.utf8_text(source).ok()
    }

    /// The name of the function or other item `node` defines, like a module
    /// or class, if it has one, so code can be placed by what it's in.
    fn item_name<'t>(&self, node: tree_sitter::Node<'t>, source: &'t [u8]) -> Option<&'t str> {
        if self.is_function(node, source) {
            return self.function_name(node, source);
        }
        node.child_by_field_name("name")?.utf8_text(source).ok()
    }

    /// The name of the module-private function `node` defines, if it defines
    /// one. Modules each keep their own helpers like these, so ones sharing a
    /// name across modules are often copies. Methods are left out, since a
    /// trait or interface makes types share their names.
    fn private_function<'t>(
        &self,
        _node: tree_sitter::Node<'t>,
        _source: &'t [u8],
    ) -> Option<&'t str> {
        None
    }

    /// Whether `node` opens a level of control flow nesting, like a branch,
    /// loop or closure passed inline. Only control flow counts, so markup and
    /// literals laid out over many lines don't.
    fn opens_nesting(&self, _node: tree_sitter::Node, _source: &[u8]) -> bool {
        false
    }

    /// Whether `node` is test code inside a file that isn't otherwise a test.
    fn is_test_item(&self, _node: tree_sitter::Node, _source: &[u8]) -> bool {
        false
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

/// The file's language and syntax tree, if its language has a grammar.
pub fn parse(path: &Path, bytes: &[u8]) -> Option<(&'static dyn Language, tree_sitter::Tree)> {
    let lang = for_path(path)?;
    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(&lang.grammar(path)?)
        .expect("grammar is compatible with the tree-sitter version");
    Some((lang, parser.parse(bytes, None)?))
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
