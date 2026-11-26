---
name: workbench
description: Check code quality in this repo with the workbench CLI, which finds duplicated code, hotspots and long files. Use after writing or changing code, before committing, and when asked about code quality or what to refactor.
---

# Workbench

`workbench` is a CLI installed in this repo's environment. Run it from anywhere inside the repo.

## After making changes, before committing

Run `workbench check`. It compares the working tree (staged, unstaged and untracked files) with `HEAD` and reports only problems your changes introduced, not ones that were already there. On a branch, pass `--base main` to check everything since the branch started.

- Exit 0: nothing introduced. Carry on.
- Exit 1: problems found, listed on stdout.
- Exit 2: workbench couldn't run, such as a bad `--base`. The error is on stderr.

Each finding is currently duplicated code:

```
Duplicated code
  new       src/billing.rs:40-58
  existing  src/orders.rs:12-30
```

`new` is code you wrote or changed. `existing` is code it structurally matches, even if names and values differ. Read both, then reuse the existing code, or extract a shared function that both call, and run `check` again. If there's no `existing` line, you wrote the same code more than once.

Duplication is fine when the copies are meant to evolve independently, or for test setup that reads better inline. In that case leave it and tell the user why, rather than contorting the code to silence the check.

## When asked what to refactor

Run `workbench report --text`. It gives file length trends for the whole repo and for each language, then lists:

- **Hotspots:** files ranked by lines × changes in the last 90 days. Long files that keep changing are where refactoring pays off most.
- **Duplicated code:** the largest groups of structurally identical code, as `lines × copies` followed by each copy's location.

Before significantly reworking a file, run `workbench file <path>` to see its history, hotspot rank and the code it duplicates.

## Limits

- Duplicate detection covers Rust, TypeScript, JavaScript and Elixir. It finds copies with renamed identifiers and literals, not code that was rewritten with a different structure.
- Hotspots use line count as a stand-in for complexity.
