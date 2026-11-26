// Each method hands the call to whichever variant is inside. Without a macro
// the match has to be written once per method, and each is plain to read.

impl Entry {
    fn path(&self) -> &Path {
        use self::EntryInner::*;
        match *self {
            Stdin => Path::new("<stdin>"),
            Disk(ref x) => x.path(),
            Archive(ref x) => x.path(),
            Remote(ref x) => x.path(),
        }
    }
}
