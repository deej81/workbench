// Settings that will move to `.workbench/config.toml` once workbench reads one.

/// When literal values make up at least this percentage of a block of code's
/// text, duplicate detection compares the values too instead of ignoring them.
/// Data like a table of struct entries is mostly values, and entries that only
/// share their shape aren't copies of each other. Code is usually well under
/// this, and 100 turns it off.
pub const DUPES_LITERAL_PERCENT: usize = 50;
