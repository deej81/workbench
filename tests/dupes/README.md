# Duplicate detection cases

Each folder under `wanted/` is one case: a few files that copy each other in a
way someone would want to merge. `wanted_duplicates_are_found` in
`src/dupes.rs` checks that `workbench dupes` reports a group with a copy in
every file of every case, and lists the cases it misses.

To add a case, make a folder named after what makes it a copy, put each copy in
its own file with the language's extension, and say why it's worth merging in a
comment at the top of the first file. Comments don't affect detection.
