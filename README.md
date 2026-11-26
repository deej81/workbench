# Workbench

Workbench is a Rust CLI that runs in a git repo and generates code quality metrics and refactoring insights for your codebase.

## Status

Early. Most of this README is the design; what works today:

- File length stats (median, mean, max), overall and per language
- Hotspots: lines × changes in the last 90 days, restarting the count after a file is rewritten
- Structural duplicate detection for Rust, TypeScript, JavaScript and Elixir
- An HTML report charting these over the repo's git history, with a section per language

Languages detected: Rust, TypeScript, JavaScript, Elixir, CSS, Shell and Markdown. Nothing is stored yet; each run reads git history from scratch.

## Usage

Run inside any git repo:

```sh
workbench          # file length stats for the working tree
workbench dupes    # top duplicated code
workbench report   # writes .workbench/report.html (or --out <path>)
```

Add `.workbench/report.html` to the project's `.gitignore`.

## Quality metrics

Each metric is summarised across the repo with median, mean and max.

Function-level:

- Function length
- Cyclomatic complexity
- Nesting depth

File-level:

- File length
- Churn (lines added and removed over a recent window)
- Change frequency
- Author count
- Compiler warnings (recorded from install onwards, not backfilled, since old commits may not build)
- Test coverage (recorded from install onwards, as above)

Directory-level:

- Files per directory
- Directory depth
- Cross-directory imports (reaching into another directory's internals rather than its public entry point)

(Add more here over time.)

## plugin architecture

we want to allow plugins per repo to gather metics too. Thse maybe written to target specific concerns a developer may have within their repo. Perhaps they're seeing a service explosion and want to instrument that over time? Or they want to eliminate some legacy code references and want no more to be added.

### Recording over time

Metrics are stored in a local SQLite database (`.workbench/metrics.db`, gitignored) rather than a committed file, so history can be backfilled and nothing clutters diffs.

- Results are cached per file version (git blob), so each commit only analyses the files it changed.
- Each metric has a version number. When workbench adds or changes a metric, the missing or outdated values are recomputed.

## Refactoring opportunities

### Hotspots

Rank code by complexity × change frequency. Complex code that keeps changing is where refactoring pays off first.

### Data clumps

Find groups of parameters that keep appearing together across functions, like `(start, end, tz)`. These usually want to become a type.

### Stale feature flags

Find flags and config switches that have had the same value for a long time. The branch that never runs is effectively dead code. How do we detect feaure flags changing in production? Do we simply highlight ones that have been around for a while?

### Dead code detection

Find code that nothing references.

### Code location analysis

Use commit history to find files that change together but live apart. Code that changes together should live together.

### Redundant comments

Find comments that just restate what the code does. They add noise and drift out of date. This is especially common in AI-generated code. Comments should explain *why* the code is the way it is, never *what* it does.

### Code duplication

`workbench dupes` finds exact and renamed copies first, by matching tree-sitter syntax trees with names and values ignored, and embeddings of functions and classes can later find near-duplicates that differ in structure. Duplication can be fine, for example when the copies change independently (see above).

### Inconsistent conventions

Find concerns handled in several different ways across the codebase, such as error handling or naming. Common when code is generated piecemeal.

## Language support

Workbench detects the languages and runtimes in a repo and uses a strategy for each, e.g. how to parse it and how to collect compiler warnings.

Some things, like running tests for coverage, vary too much between repos to guess. For these, the repo provides a script in `.workbench/` that outputs a standard format (e.g. LCOV for coverage), and workbench just runs it and reads the result. The same script approach can override the default strategy for compiler warnings.

## Onboarding

Some metrics work out of the box, such as anything read straight from the source and git history. Others need an agent, guided by the skill, to set up per-repo scripts. How onboarding works across these two is still to be thought through.

## Output

- **Humans:** an HTML report showing metrics at HEAD and trends over time, with the worst offenders first.
- **Agents:** a skill describing how to run workbench and read its output. The key use is checking the current diff before committing, so problems are caught while the agent is still working.

## Installation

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

The agent skill will be installed alongside it once it exists.

## Configuration

Project settings live in `.workbench/config.toml`, which is committed so the whole team shares them.

## secrets - we'll need some sort of open router or similar token for embeddings potentially - keyring?


