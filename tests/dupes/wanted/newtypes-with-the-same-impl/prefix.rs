// Two newtypes with the same impl could be one type.

impl Prefix {
    /// Create a new Prefix from the given argument value provided by the user.
    pub(crate) fn new(os: &OsStr) -> anyhow::Result<Prefix> {
        let Some(string) = os.to_str() else {
            anyhow::bail!(
                "value must be valid UTF-8 (use escape sequences \
                 to provide a value that is not valid UTF-8)"
            )
        };
        Ok(Prefix(Vec::unescape_bytes(string).into()))
    }

    /// Return the raw bytes of this value.
    pub(crate) fn into_bytes(self) -> Vec<u8> {
        self.0.into()
    }
}
