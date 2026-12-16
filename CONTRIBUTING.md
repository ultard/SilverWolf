# Contributing

## Checks

Run these in `dumper/`, `agent/`, `shared/pe/` and `shared/session/` before opening a pull request:

```sh
cargo fmt --check
cargo clippy --all-targets
cargo test
```

## Game versions

Updating to a new game version should be a tool run plus a review of the output diff. Code uses readable names only. Obfuscated client names appear only as data, never as identifiers.

## Code

- Names say what the thing is: `unpaid_invoices`, not `data`. Full words: `count`, `response`, `player`, not `cnt`, `resp`, `plr`. Common short terms stay: `id`, `uid`, `url`, `json`.
- Booleans read as questions: `is_active`, `has_access`, `can_edit`.
- One name per concept across the codebase.
- No `Manager`, `Helper`, `Utils`, `Common` or `Misc` types or modules. A type has one job and is named after it.
- No wrapper types, single-implementation traits or pass-through functions.
- At most three levels of nesting inside a function. Use guard clauses and early returns, and move deep bodies into named functions.
- Comments only where the code cannot explain itself. Prefer renaming or restructuring.
- Imports grouped by purpose: `std`, external crates, workspace crates, then logging.

## Commits

- [Conventional Commits](https://www.conventionalcommits.org): `type: subject`, imperative, lowercase after the colon, no period, at most 72 characters. Types: `feat`, `fix`, `refactor`, `perf`, `docs`, `test`, `build`, `ci`, `chore`, `style`, `revert`.
- The subject says what changes, not which files were touched. Add a body only when the reason is not obvious from the diff.
- Breaking changes use `!`, and the body says what breaks.
- One logical change per commit. Formatting and refactoring go in separate commits from behavior changes.
- Branches are named `type/short-description`.

## Game files

Do not commit game files, dumps or session files.
