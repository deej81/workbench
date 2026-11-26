use super::Language;

pub struct Shell;

impl Language for Shell {
    fn name(&self) -> &'static str {
        "Shell"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["sh", "bash", "zsh"]
    }
}
