---
name: workbench
description: Check code quality in this repo with the workbench CLI, which finds duplicated code, hotspots and long files. Use after writing or changing code, before committing, and when asked about code quality or what to refactor.
---

# Workbench

`workbench` is a CLI installed in this repo's environment. Run it from anywhere inside the repo. Each subcommand takes `--help`.

## After making changes, before committing

Run `workbench check`. It compares the working tree (staged, unstaged and untracked files) with `HEAD` and reports only failures and warnings your changes introduced, not ones that were already there. It can't see what you've already committed, so on a branch, or after committing as you go, run `workbench check --base main` before you merge or hand the work over. Otherwise failures from earlier commits slip through.

- Exit 0: no failures introduced. There may still be warnings, listed on stdout, which deserve a look too.
- Exit 1: failures found, listed on stdout.
- Exit 2: workbench couldn't run, such as a bad `--base` or a plugin measure that failed. The error is on stderr.

A failure is a measure in `.workbench/config.toml` your changes took over its `fail` limit, or made worse where it already was:

```
src/report/mod.rs  debt 3 -> 6
  Long function (fail)
    src/report/mod.rs:152-262  gather
    124 lines (fail 80), was 106
    Split it into steps that each have a name.
```

Warnings follow the failures. Code your changes added that may duplicate other code is one, never a failure, since duplicate detection finds code alike in structure and can't tell a copy from a coincidence, or a deliberate copy from a mistake:

```
Warning: possible duplicate  dupes-a3f9
  new       src/billing.rs:40-58
  existing  src/orders.rs:12-30
  differs in: invoice / order, Invoice.total / Order.total
  These match in structure, which doesn't make them copies. If a fix to one would need to reach the other, reuse the existing code or extract a shared version; if not, leave them.
```

`new` is code you wrote or changed. `existing` is code it structurally matches, even if names and values differ, and `differs in` lists the names and values that do, or says `identical`. Read both and decide whether they're copies that must stay in step. If they are, reuse the existing code or extract a shared function that both call, and run `check` again. If there's no `existing` line, the matches are all in code you wrote.

Duplication is fine when the copies can drift apart without anything breaking, or for test setup that reads better inline. In that case leave it and tell the user why, rather than contorting the code to silence the check. If they agree, record it as reviewed (see Reviewing findings).

A file's debt is shown before and after your changes: each value over a measure's `warn` limit adds its `warn_cost` (1 by default), and each over `fail` adds its `fail_cost` (3) instead, so 0 means nothing is over a limit. Function length is a function's own lines, leaving out functions nested in it, and nesting counts control flow, not indentation. Fix a failure the way its last line says, and run `check` again. Code that was over a limit before and that you didn't touch isn't reported.

Code your changes took over a measure's `warn` limit, or made worse where it already was, is a warning too:

```
Warning: long function
  src/report/html.rs:502-576  chart
  75 lines (warn 40), was 70
```

They don't fail the check. Duplicate detection runs in `check` and layout and coupling don't, unless `check` under `[tools.dupes]`, `[tools.layout]` or `[tools.coupling]` in `.workbench/config.toml` says otherwise. Coupling in `check` is that of the files your changes touch, from committed history, so it's worth knowing while you're in those files rather than something your changes did. Tool findings are suggestions: workbench can't be sure of any, so none fails and each can be reviewed. Only measures fail.

`workbench validate` lists every value over a `fail` limit across the repo, whether your changes caused it or not, and exits 1 if there are any. `--warn` adds every warning, including all duplicated code. Use it when asked what the repo's state is, not to check your own changes.

## When asked what to refactor

Run `workbench report --text`. It runs in this order:

- **Status at HEAD:** failures, warnings, tool findings and stale reviews, much as `validate --warn` would count them.
- **Debt:** the repo's debt per 1,000 lines now and at the start of the last 90 days, then:
  - **Hotspots:** code files, and any file the repo's own measures apply to, ranked by changes in the last 90 days × their debt, leaving out files changed fewer than 3 times. `[hotspots]` in `.workbench/config.toml` can change both. Under each are the readings over limits that make up its debt. Files that are hard to work with and keep changing are where refactoring pays off most.
  - **Debt rising** and **Debt falling:** the same kinds of files, whose debt rose or fell over those 90 days, with the readings that moved it.
- **Measures:** each `[[measure]]` with its limits and costs, how many readings are over each, the debt it adds, and its worst readings.
- **Tool findings:** below.
- **Statistics:** how file length and complexity moved over the window, for the whole repo and each language, and how many commits that covers. No limits apply to these. In a slow-moving repo a handful of commits shows no trend; offer to widen `window_days` under `[hotspots]` in `.workbench/config.toml`, which sets the window for Hotspots too.

The tool findings are:

- **Duplicated code:** the largest groups of structurally identical code, as `lines × copies` followed by each copy's location and a `differs in` line. Groups spanning files come first. Where a commit whose message says "fix" changed some copies after all of them existed and not the others, a `fix missed copies` line names it and the copies it didn't change, and those groups come first of all. The report shows only the top groups; `workbench dupes` lists all of them.
- **Same name:** private functions with the same name in several files whose code is alike enough to be copies, even when they're too short to be duplicated code. Versions that differ in structure are split by `|`, and those come first, since copies of one function that no longer match are where a rule or fix reached some places and not others. `identical` and `differs in` work as for duplicated code.
- **Layout:** features built alike, like several games, where one lacks a file most of the others have, or each keeps the same kind of file somewhere different. `{}` in a path stands for each feature's name. `workbench layout` prints the same list.
- **Coupling:** pairs of files apart, in different directories and not a file and the directory named after it, that changed together in at least 5 commits in the last 90 days, and in at least half of the less-changed file's. Each line gives each file's commits, then `N together, P%`: the commits changing both, and their share of the less-changed file's. A file coupled with two or more files of one directory, each changing with it too seldom to list alone, is listed with the directory instead, as `dir/ (commits; a.rs 3, b.rs 2)`: the commits changing any of those files, then each with its commits together with the file. Commits changing more than 20 files are left out. `workbench coupling` prints the same list.

The duplicate findings end by saying what they can't find. The report's lists are where to start, not everything there is: copies written in different shapes, and short expressions repeated across files, are still worth looking for once you've read the findings.

The report is a list of things to look at, not a to-do list. Sort each finding into signal or noise before acting on it. As with `check`, leave the noise and tell the user why.

### Duplicates

A `fix missed copies` line is the strongest lead: run `git show` on the commit and check whether the copies it didn't change need the same fix. A fix to one copy's own values, like a translation, needn't reach the others.

Read the `differs in` line next. It names what differs between the copies, often enough to rule a match out without opening both files. `identical` copies in different modules are the strongest candidates.

The key test is accidental drift: if one copy changed and the others didn't, would something break? If a fix or a rule change in one copy must reach the others, the duplication matters, wherever the copies sit. If the copies can safely diverge, leave them.

For a name with several versions, compare what each one checks or handles. A version doing less than the others, like one missing a case or a check, is the likely copy that was left behind.

Other signs a group is worth refactoring: the copies sit in different modules, and a shared function would have a name that means something in this domain.

Usually noise:

- Sibling clauses of one function, like a run of Elixir `handle_event` clauses that already share helpers.
- Short `with` chains or pipelines over helpers already extracted.
- Test fixtures and setup.

### Layout

A missing file is often deliberate: a feature that needs no admin page or fixtures. It matters when the siblings really do the same job, so someone looking for one feature's piece won't find it where the others keep theirs. A kind of file in a different place per sibling is the stronger signal, and usually fixed by moving files to match the majority. Check the project's docs for a stated layout before proposing moves.

### Coupling

Some coupling is expected: docs and tests changing with the code they describe, or a file listing commands changing whenever one is added. Those are noise. A pair is signal when the two files hold one concept between them, so a change to it has to be made in both places, like a rule checked in one module and its message built in another. Run `git log --stat -- <a> <b>` and read the commits that list both files, asking whether each was one change to one idea. For a file and a directory, give `git log` the file and each of the directory's files listed. If so, propose moving that idea into one place, or the files next to each other; if the files only share a caller or a release, leave them.

### Hotspots

Docs and stylesheets change often by design. For a code file, before proposing a split:

- Read the repo's CLAUDE.md and architecture docs. Project rules can make a long file deliberate, like one process that owns every write to a resource.
- Check whether it was already split: sibling files next to it mean the work may be done or underway.
- Run `workbench file <path>`. Its history, peak size and debt trend separate a file that keeps growing from one that has settled. It's slow, so save it for files you're seriously considering.
- Run `workbench measure function-lines <path>` to see which functions make it long, one per line as `name start-end lines`. Lines are a function's own, leaving out functions nested in it. `nesting-depth` gives each function's control-flow nesting the same way, and `file-lines` the file's length.

## Reviewing findings

Each tool finding is printed with an id, like `dupes-a3f9`, `layout-7c21` or `coupling-1e7d`. Once one has been judged fine, `workbench review <id> --reason "..."` records it in `.workbench/reviewed.toml`, which is committed, and it's left out of `check`, `validate`, `dupes`, `layout`, `coupling` and the report until the code it's about changes. Only record a finding the user agrees is fine, since a review hides it from everyone. Write the reason for whoever sees the finding next, as it's shown to them if it comes back. Several findings sharing an id, like copied blocks between the same functions, are reviewed together.

A finding back since its code changed says `previously reviewed: "<reason>", since changed`. Check whether the reason still holds for the code as it is now, and if it does, review it again. A duplicate whose copies a fix missed comes back saying `but a fix missed copies`, as that shows they had to stay in step after all. A coupling finding comes back when how often the files change together moves well away from what was reviewed. `workbench validate --warn` warns of a `stale review` that matches nothing found now, like one of code since deleted; remove it from the file.

Measures can't be reviewed. A value over a limit that's fine calls for a higher limit or an ignored path.

## Skipping paths

`.workbench/config.toml` lists paths workbench skips: `[ignore]` for everything, `[measures]` for every measure (debt and hotspots, and their part of `check` and `validate`), `ignore` in a `[[measure]]` for that one, `[tools]` for every tool, and `[tools.dupes]`, `[tools.layout]` and `[tools.coupling]` for one each. If findings come from generated or vendored code, offer to add its path there. It only skips paths; it can't silence a pattern of code.

## Tracking a pattern

When the user wants to track a pattern, like uses of an API being phased out, add a plugin measure: a `[[measure]]` in `.workbench/config.toml` whose command reads a file on stdin and prints one whole number, like `grep -c "ServiceLocator\." || true` (grep exits 1 when it finds nothing). Put any script it needs in `.workbench/measures/`. Limit it to the right files with `paths`, and set `warn` and `fail` to the most it should allow. Test it with `workbench measure <name> <file>`, which prints its number or its error. Plugins only run once trusted, so until then it prints a notice and exits 1. You must never run `workbench trust` yourself: ask the user to review the command and run it. You may have only just opened this repo, and its config can run anything.

## Limits

- Duplicate detection covers Rust, TypeScript, JavaScript and Elixir. It finds copies with renamed identifiers and literals, and private functions sharing a name, not code that was rewritten with a different structure under another name.
- Complexity is total indentation, a language-neutral stand-in until code is parsed per language. It grows with length as well as nesting.
