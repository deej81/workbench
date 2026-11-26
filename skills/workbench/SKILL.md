---
name: workbench
description: Check code quality in this repo with the workbench CLI, which finds duplicated code, hotspots and long files. Use after writing or changing code, before committing, and when asked about code quality or what to refactor.
---

# Workbench

`workbench` is a CLI installed in this repo's environment. Run it from anywhere inside the repo.

## After writing code

Run `workbench dupes` and look for any group that includes a file you changed. A match means the code you wrote already exists elsewhere, even if names differ. Prefer reusing or extracting the existing code over keeping both copies, unless the copies are meant to evolve independently.

## When asked what to refactor

Run `workbench report --out /tmp/workbench-report.html` and read the HTML. Each section lists:

- **Hotspots:** files ranked by lines × changes in the last 90 days. Long files that keep changing are where refactoring pays off most.
- **Duplicated code:** the largest groups of structurally identical code.

Run `workbench` alone for overall file length stats.

## Limits

- Duplicate detection covers Rust, TypeScript, JavaScript and Elixir. It finds copies with renamed identifiers and literals, not code that was rewritten with a different structure.
- Hotspots use line count as a stand-in for complexity.
