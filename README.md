# Workbench

Workbench is a Rust CLI that runs in a git repo measuring basic code quality metrics and providing tools to identify refactoring opportunities. This is particularly useful for codebases making use of coding agents where workbench can be configured to maintain metrics at a desired level over time.

Day to day you'll use two commands:

- `workbench check` looks only at your outstanding changes: the problems they introduce compared with the last commit, or with `--base <rev>`, a branch. Run it before committing. Problems already in the repo that your changes didn't touch aren't reported, so you can adopt workbench without fixing everything first.
- `workbench validate` gives you the full status: every failure in the repo, changed or not, and with `--warn`, every warning too. Run it in CI once the repo is clean, to keep it that way.

Both report on two kinds of thing: measures and tools.

## Measures

A measure looks at a file and produces a number. For example take function length, which `workbench init` sets up in `.workbench/config.toml` like this:

```toml
[[measure]]
name      = "function_lines"
about     = "Long functions do several things at once, so they're hard to name, test and change safely."
command   = "workbench measure function-lines"
warn      = 40
fail      = 80
warn_cost = 1   # optional, the default
fail_cost = 3   # optional, the default
```

Every function gets a reading: its length in lines. A 30-line function is fine. A 60-line function is over `warn`, and a 100-line one is over `fail`.

**Limits.** If you write a 60-line function, `check` warns you. If you write a 100-line one, or add to a function that's already over 80, `check` fails. An old 100-line function you didn't touch doesn't bother `check`, but `validate` fails on it, along with every other reading over `fail` in the repo.

**Debt.** Debt measures what's already over the limits. Each reading over `warn` costs `warn_cost`, and each one over `fail` costs `fail_cost` instead. A file's debt is the total over all its functions and measures, so 0 means nothing is over a limit and more debt is worse. A file with that 60-line function and that 100-line one has 1 + 3 = 4 debt from function length. Measures run over the git history, so you can see each file's debt change over time, and `workbench report` ranks files by it. Raise a measure's costs to make it matter more, or lower them for one that's only a nudge.

The other built-in measures work the same way:

- `nesting_depth`: the control-flow nesting depth of each function (warn 4, fail 6)
- `file_lines`: the length of the file, one reading per file (warn 500, fail 1000)

You can easily add your own: any command that's given a file and prints a whole number can be a measure, such as a count of an API you're phasing out. See [Writing a plugin](#writing-a-plugin).

## Tools

Tools look at the codebase as a whole and find places that might benefit from attention. Unlike measures, they only suggest: their findings warn but never fail. The built-in tools are:

- `workbench dupes`: structurally duplicated code
- `workbench layout`: features laid out unlike their siblings
- `workbench coupling`: files apart that keep changing together

A finding is a prompt, not a verdict, and some turn out to be deliberate. Once you've judged one fine, `workbench review <id> --reason "..."` records it in `.workbench/reviewed.toml`, and it's left out until the code it's about changes. Measures can't be reviewed: a reading that's fine calls for a higher limit or an ignored path.

## Seeing the results

Beyond `check` and `validate`, two commands help you explore:

- `workbench report`: an HTML report of measures over time, hotspots, and each tool's findings. `--text` gives a compact version for agents.
- `workbench file <path>`: everything workbench knows about one file.

## Status

Early. What works today:

- Measures and debt: function length and nesting depth per function, and file length, each with warn and fail limits and costs in `.workbench/config.toml`, totalled for every version of every file
- Plugin measures: a repo's own commands that count something per file, like uses of an API being phased out, run only once `workbench trust` has recorded them
- `workbench check`: measures your changes took over a limit or made worse, following moved files, and duplicated code they added, as a warning
- `workbench validate`: every value over a measure's `fail` limit, wherever it is, and with `--warn`, warnings and tool findings too
- Hotspots: changes in the last 90 days × the file's debt, restarting the count after a file is rewritten, for files changed at least 3 times, and the files whose debt rose or fell most over those days
- Structural duplicate detection for Rust, TypeScript, JavaScript and Elixir, plus private functions sharing a name in several files, and fixes that changed some copies and not the others
- Sibling layout: features built alike, like several games, that keep the same kind of file in different places
- Change coupling: files apart that keep changing in the same commits, as one concept spread across places
- Reviewed findings: `workbench review` records a tool finding as fine in `.workbench/reviewed.toml`, leaving it out until the code it's about changes
- A report, as HTML or as text for agents, of debt, measures and tool findings over the repo's git history, with a page per listed file
- Repo statistics: file length and complexity (median, mean, max), overall and per language, where complexity is total indentation, in levels of the file's own indent width

Languages detected: Rust, TypeScript, JavaScript, Elixir, CSS, Shell and Markdown. Nothing is stored yet; each run reads git history from scratch.

[Design](#design) describes how what's built works, and [Roadmap](#roadmap) where it's heading.

## Usage

Run inside any git repo:

```sh
workbench                # how to use it, plus file length stats
workbench init           # set up .workbench/: its config, and gitignoring its generated files
workbench init --skill   # also install the Claude Code skill
workbench check          # problems your uncommitted changes introduced (or --base <rev>)
workbench validate       # every value over a fail limit, changed or not (--warn for warnings too)
workbench dupes          # all duplicated code
workbench layout         # features laid out unlike their siblings
workbench coupling       # files apart that keep changing together
workbench review <id> --reason "..."  # record a tool finding as reviewed and fine
workbench report         # writes .workbench/report.html (or --out <path>)
workbench report --text  # the report as compact text, for agents
workbench file <path>    # what workbench knows about one file
workbench measure <name> <path>  # one measure of one file: a built-in like function-lines, or any in the config
workbench trust          # let this repo's plugin measures run, once you've reviewed them
workbench version        # the version and commit this build came from
```

`init` is safe to rerun. It keeps existing files, except the skill, which it updates to match the installed version.

## Installation

### From a clone

If you have this repo checked out, install the binary into `~/.cargo/bin`, which needs to be on your `PATH`:

```sh
just install   # or: cargo install --path . --locked
```

`workbench` then works in any git repo. It installs a copy, so run it again after pulling to update; `workbench version` shows the commit the installed copy was built from. `just uninstall` removes it.

A copy built in the Nix dev shell depends on libraries in `/nix/store`, so it only runs on the machine it was built on. With Nix you can instead run `nix profile install .` from the clone, and `nix profile upgrade workbench` after pulling. That rebuilds from scratch, but doesn't depend on the dev shell.

### From GitHub

Workbench is installed as a binary through Nix:

```sh
nix run github:deej81/workbench -- report   # try it without installing
nix profile install github:deej81/workbench
```

Or add it to a project's flake so everyone working on it has it:

```nix
inputs.workbench.url = "github:deej81/workbench";
# then in the dev shell:
packages = [ inputs.workbench.packages.${system}.default ];
```

However it's installed, `workbench init --skill` installs the agent skill in a repo.

## Design

### Measures and debt

A file's debt comes from measures, each with `warn` and `fail` limits in `.workbench/config.toml`. Function length and nesting depth are measured per function, and file length per file. A function's length is its own lines, leaving out functions nested in it, and functions that are mostly values don't count. Nesting is control flow from the syntax tree, not indentation, which also counts markup and continuation lines. The defaults, 40/80, 4/6 and 500/1000, flag the worst few percent of functions in the fixture repos.

Built-in measures are declared like any other, as `workbench measure <name>` commands that workbench runs in-process. A repo adds its own the same way: a command given a file's path that prints a whole number, such as a count of a pattern it's phasing out. Past versions are measured from temporary copies, with the real path in `WORKBENCH_PATH`, so a command's output must depend only on the file's contents. That's what lets results be cached per blob and command.

Each reading over `warn` costs the measure's `warn_cost`, and one over `fail` costs its `fail_cost` instead, 1 and 3 by default. A file version's debt is the total over its measures and functions. From the debt over time, workbench shows the files getting worse fastest, the debt a diff adds or removes, the repo's debt per 1,000 lines, so it doesn't rise just because the repo grew, and each file's debt history.

`check` fails when a diff takes code over `fail`, or makes code already over it worse, and warns the same way for `warn`. Code over a limit that the diff didn't touch isn't reported. `validate` lists every value over `fail` wherever it is, and with `--warn`, every value over `warn` too.

**Hotspots** rank code by change frequency × debt, showing the readings over limits that make up the debt. Code that's hard to work with and keeps changing is where refactoring pays off first. Files with no debt drop out, however big they are. Changes are counted over the hotspot window, 90 days by default, restarting after a file is rewritten, and only files changed at least 3 times are listed.

### Tools

Measures decide; tools suggest. A tool finds places worth a look from the code and its history alone, and each place is a finding. A finding is a prompt, not a verdict; some turn out to be deliberate, so every finding can be reviewed and none can fail. A check certain enough to fail belongs with the measures, as a count with `fail = 0`, which a plugin measure can already be.

Once someone has judged a tool finding fine, `workbench review <id> --reason "..."` records it, by the id each finding is printed with, like `dupes-a3f9`. The finding is then left out of `check`, `validate`, the tool's own command and the report until what was reviewed changes, when it's reported again with its reason. A finding is matched by what it's about, from paths and names alone so it survives upgrades to workbench and its grammars: for duplicated code, each copy's file and the functions and types it's in, so moving a copy within its file keeps the review, for layout, the siblings and the role or kind of file, and for coupling, the two files, or the file and the directory, whichever of its files are listed with it. What was reviewed is kept as a hash: of each copy's code without comments or layout, of which siblings lack the role or where each keeps the kind of file, or of how coupled the files are, to the nearest quarter, so a commit or two seldom brings it back but a move from half the time to nearly always does. A copy added makes a different finding, and several copied blocks between the same functions are one. A duplicate whose copies a fix missed is reported regardless, since that shows they had to stay in step. `validate --warn` warns of a review matching nothing now, so it can be removed. Measures can't be reviewed: a value that's fine calls for a higher limit or an ignored path.

- **Sibling layout.** `workbench layout` finds features built the same way, like three games, from their paths alone. A feature's name at the start of a path component, as in `live/countdown_live.ex`, gives the file a role, `live/{}_live.ex`. Names sharing many roles are grouped as siblings, merging the most alike first so a feature resembling one sibling isn't chained on. It reports roles most siblings have and some lack, and one kind of file, like `components.ex`, in a different place per sibling. Only text files count, a kind of file needs the feature's name in its own name or directory, and a group needs three siblings, since two can't outvote each other.
- **Change coupling.** `workbench coupling` uses commit history to find files that change together but live apart, since code that changes together should live together. Over the first-parent commits in the hotspot window, it counts the commits changing each file and those changing both of a pair, and reports pairs living apart changed together in at least 5 commits and in at least half of the commits changing the less-changed of the two. A file and the directory named after it, like `check.rs` and `check/`, count as one place, since they hold one module between them. Measuring against the less-changed one means a file changing with everything, like a README, doesn't hide a small file that only ever changes with it. A file can also be coupled with a set of siblings that each change with it too seldom to report, like a file holding a hook for each language with every language file. So two or more files of one directory, each changed with the file in at least 3 commits and in half of the less-changed one's, are taken as a whole, counting the commits changing any of them, and reported as the file and the directory when together they pass the same bar. Their pairs with the file are left to that finding rather than reported again. Commits changing more than 20 files are skipped, as reformats, renames and moves change files together for reasons of their own. Only files there now count, as a deleted or renamed-away path can't be moved; renames aren't followed, so a renamed file's count starts again. Some coupling is expected, like docs changing with the code they describe or a list of commands with each command.
- **Code duplication.** `workbench dupes` finds exact and renamed copies by matching tree-sitter syntax trees with names and values ignored. Values are still compared in SQL queries, which are what a database call does, including clauses like `"WHERE a.id = ?"` passed to a query builder. The clauses choosing which rows an Ecto query reads, like `join:` and `where:`, are also compared on their own, values included, so a check repeated in queries that otherwise differ, such as that a record belongs to the user, is still found. Values are compared too in blocks that are mostly values, such as tables of data or translations, where entries that only share a shape aren't copies. "Mostly" is `DUPES_LITERAL_PERCENT` in `src/config.rs`, 50% by default. Tests and benchmarks are skipped, because they're often written out in full on purpose: files by the usual naming conventions, listed in `.workbench/config.toml`, and tests inside source files such as Rust's `#[cfg(test)]` modules. So are Ecto migrations: one never changes once run, so a later one repeating it to undo it can't drift. Long lists of names, like TypeScript unions, are compared by their names, since the names are all they hold. A function written as several clauses, like Elixir's `def`s, is compared as a whole, along with the values its clauses dispatch on. A copy is only reported when at least `DUPES_DRIFT_PERCENT` of its tokens, 55% by default, hold logic that could drift apart, so signatures kept in step by a trait or interface, values-only bodies and calls passing parameters straight through don't count. Groups spanning several files come first, since copies in one file are often kept side by side on purpose, and each group says which names and values its copies differ in, or that they are identical. Private functions sharing a name in several files are compared too, however short, as helpers each module keeps its own copy of: free functions in Rust, `defp`s in Elixir, and unexported top-level functions in TypeScript and JavaScript. Those whose names and values are at least `NAMESAKES_ALIKE_PERCENT` alike, 50% by default, are reported, so unrelated helpers sharing a generic name like `decode` aren't, and those that have drifted into different structures come first. Where no two of several copies match, they're variants, like a function per locale, rather than copies of one, and aren't reported. In `dupes` and the report, git history shows where a commit whose message says "fix" changed some copies, after all of them existed, and not the others, and those groups come first, since the copies it missed may still need it. Each copy's history is a `git log -L`, run in parallel. Copies identical now were changed alike in the end, so they're left out. Embeddings can later find near-duplicates that differ in structure. Duplication can be fine, for example when the copies change independently.

### Language support

Workbench detects the languages in a repo and uses a strategy for each: how to parse it into functions, what counts as nesting, and which files are tests.

### Output

- **Humans:** `workbench report` writes an HTML report in the order this README introduces things. An overview first: failures, warnings and tool findings at HEAD, much as `validate --warn` counts them, the repo's debt per 1,000 lines and how it moved, and the top hotspots. Then debt: hotspots, and the files whose debt rose or fell most. Then each measure, with its limits, how many readings are over them, and its worst readings. Then each tool's findings, with their review ids. Repo statistics come last. Each listed file gets a page with its debt history and readings over limits.
- **Agents:** `workbench report --text` gives the same in compact text, and a skill describes how to run workbench and read its output. The key use is checking the current diff before committing, so problems are caught while the agent is still working.

### Configuration

`.workbench/config.toml`, written by `init` and committed so the whole team shares it, lists paths to skip: for everything, for every measure, for every tool, and for each tool on its own, where duplicate detection skips tests, benchmarks and migrations by default, and coupling skips docs and tests. Each tool also sets whether `check` and `validate` run it: duplicate detection by default, and layout and coupling not, as a feature missing a file is often deliberate and some files are expected to change together. Coupling in `check` is that of the files the changes touch, whether or not they added to it. Patterns are gitignore-style. Keeping them here rather than in a `.ignore` file means ripgrep still searches those paths.

It also sets the hotspot window and the fewest changes that count as churn, and lists measures of each file, each with `warn` and `fail` levels: the most it allows before warning, and before failing. Each can also set `warn_cost` and `fail_cost`, the debt a reading over each level adds, 1 and 3 by default. Function length, nesting depth and file length are built in, and a repo can add its own as a command given a file's path that prints a number, optionally limited to some `paths` and skipping some `ignore`. `workbench check` fails on values your changes took over `fail`, and `workbench validate` on any. A section left out keeps its defaults, as does a setting left out of its section. A repo that lists any measures replaces the defaults, so one it leaves out is off.

#### Writing a plugin

A plugin is a `[[measure]]` whose command isn't one of workbench's own: it's given a file and prints one whole number. For example, to stop new uses of a service locator in C# while it's replaced:

```toml
[[measure]]
name    = "service_locator"
about   = "Being replaced by constructor injection."
command = 'grep -c "ServiceLocator\." || true'
paths   = ["**/*.cs"]
warn    = 0
fail    = 0
fail_cost = 1   # any use fails check, but adds little debt while it's burned down
```

- The command runs with `sh -c` from the repo root. Past versions of a file aren't on disk, so workbench writes each to a temporary copy with the same name, and passes it both on stdin and as `$1`. The real path, relative to the repo root, is in `WORKBENCH_PATH`. One-liners read stdin. A longer measure is easier as a script given the copy, like `command = '.workbench/measures/service_locator.sh "$1"'`. Plugin scripts live in `.workbench/measures/`.
- Workbench measures each version of a file once and reuses the result, until the command or a file in `.workbench/measures/` changes, so the number must depend only on the file's contents and path.
- Printing anything but one whole number, exiting non-zero, or taking over 10 seconds is an error naming the measure and the file, never a silent 0. `grep -c` exits 1 when it finds nothing, hence the `|| true` above.
- Plugins run code from the repo, so workbench skips them, naming each, until you've reviewed them and run `workbench trust`. `workbench trust` shows each command and the files it covers: those the command names, and everything in `.workbench/measures/`, since one script can call another. Changing any of them needs trusting again. Trust is recorded outside the repo, in `$XDG_STATE_HOME/workbench/trusted` (`~/.local/state` by default), so a repo can't trust itself.

#### Reviewed findings

`.workbench/reviewed.toml`, also committed, lists the tool findings reviewed as fine. `workbench review` writes it, replacing any earlier review of the same finding. Each entry has the tool, the fields saying what the finding is about, a hash of what was reviewed, and the reason:

```toml
[[reviewed]]
tool = "dupes"
copies = ["src/billing.rs: Invoice.total", "src/orders.rs: Order.total"]
state = "b6d2184aa4c893a0"
reason = "Invoices and orders are priced by different rules, which change apart."
```

Other settings are still constants in `src/config.rs`, and will move into the config file. Some, like the duplicate threshold, are judgement calls an agent may want to vary for a repo.

## Roadmap

None of this is built yet.

### More measures

- Cyclomatic complexity, per function.
- Churn (lines added and removed over a recent window), change frequency and author count, per file.
- Compiler warnings and test coverage, recorded from install onwards rather than backfilled, since old commits may not build. These vary too much between repos to guess, so the repo provides a script in `.workbench/` that outputs a standard format (e.g. LCOV for coverage), and workbench reads it.
- Files per directory, directory depth, and cross-directory imports (reaching into another directory's internals rather than its public entry point).

### More tools

- **Data clumps.** Find groups of parameters that keep appearing together across functions, like `(start, end, tz)`. These usually want to become a type.
- **Stale feature flags.** Find flags and config switches that have had the same value for a long time. The branch that never runs is effectively dead code.
- **Dead code.** Find code that nothing references.
- **Redundant comments.** Find comments that just restate what the code does. They add noise and drift out of date, and are especially common in AI-generated code. Comments should explain *why* the code is the way it is, never *what* it does.
- **Escape hatches.** Count and list the places code opts out of its language's safety checks, such as `unsafe` in Rust, `any` and `@ts-ignore` in TypeScript, or `String.to_atom` on user input in Elixir. Each language strategy defines its own list. These are sometimes justified, but should be rare and deliberate.
- **Inconsistent conventions.** Find concerns handled in several different ways across the codebase, such as error handling or naming. Common when code is generated piecemeal.

### Storing readings

Readings will be stored in a local SQLite database (`.workbench/metrics.db`, gitignored) rather than a committed file, so history can be backfilled and nothing clutters diffs.

- Results are cached per file version (git blob), so each commit only analyses the files it changed.
- Each measure has a version number. When workbench adds or changes one, the missing or outdated readings are recomputed.

## Open questions

- **Onboarding.** Some measures work out of the box, from the source and git history alone. Others need an agent, guided by the skill, to set up per-repo scripts. How these fit into one onboarding flow is still open.
- **Feature flag state.** Workbench can't see production, so it can't tell whether a flag is still toggled there. Is flag age in the code a good enough proxy?
- **Trust in CI/CD.** Plugin measures only run once `workbench trust` has recorded them in a user-level file, which a fresh CI runner doesn't have, so CI skips them with only a notice on stderr. CI already runs the repo's own code, so it may be fine to trust the checked-out config there, through a flag or an environment variable. But builds of pull requests from forks shouldn't run commands a contributor added.
- **Secrets.** Embeddings may need an API token (e.g. OpenRouter). Where should it live: the system keyring, an environment variable, or something else?
- **Feathers' refactorings.** Could workbench point at targets for the techniques in Michael Feathers' *Working Effectively with Legacy Code*? Raised while reviewing gizmo's report, when `db.rs` turned out to be a catch-all. Ideas: cluster functions by the SQL tables they touch to suggest an Extract Class, list calls to the clock, environment or new clients as seams, flag big functions that keep growing as places to sprout, and pair untested hotspots with characterization tests.

See [docs/prior-art.md](docs/prior-art.md) for research into similar tools.
