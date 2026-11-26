impl Entry {
    fn file_name(&self) -> &OsStr {
        use self::EntryInner::*;
        match *self {
            Stdin => OsStr::new("<stdin>"),
            Disk(ref x) => x.file_name(),
            Archive(ref x) => x.file_name(),
            Remote(ref x) => x.file_name(),
        }
    }
}
