# Duplicate detection cases

Each folder under `wanted/` is one case: a few files that copy each other in a
way someone would want to merge. `wanted_duplicates_are_found` in
`src/tools/dupes/tests/cases.rs` checks that `workbench dupes` reports a group with a copy in
every file of every case, and lists the cases it misses.

Each folder under `unwanted/` is a case of files that look alike but are fine
as they are. `unwanted_duplicates_are_not_found` checks that no group has
copies in two of a case's files.

To add a case, make a folder named after what the files share, put each one in
its own file with the language's extension, and say why it is or isn't worth
merging in a comment at the top of the first file. Comments don't affect
detection.

Some cases are cut down from code in the fixture repos:
[ripgrep](https://github.com/BurntSushi/ripgrep) (MIT or Unlicense),
[zod](https://github.com/colinhacks/zod) (MIT) and
[Plug](https://github.com/elixir-plug/plug) (Apache 2.0). Their copyright stays
with their authors.
