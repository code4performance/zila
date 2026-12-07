## Why

A package of a project (or a dependency) may be several `.zila` files merged into one module, but a standard-library package may not: the compiler embeds each one as a single file (`std_source(name)` does one `include_str!("../packages/web/web.zila")`), so a second file such as `packages/web/hpack.zila` is silently ignored and `use web` cannot see its declarations (the build fails with `type 'web.H2Frame' is not supported by the native backend`). The `web` package is already a 2,000-line file and `add-web-http2` adds about 1,500 lines of HPACK and frame code that is written and tested in a scratch local package and only waits for this. Task 1.1 of `add-web-http2` says to propose multi-file packages as a prerequisite if they do not work; the check found they do not work for the standard library, and this is that change.

## What Changes

- A standard-library package may be several `.zila` files in its directory under `packages/<name>/` (and in its Linux layer `packages/<name>/linux/`), merged into one module by the same rules as a local package: one `package <name>` line per file, `use` lines unioned, `_test.zila` files left out, a duplicate declaration across files an error naming both files.
- The compiler embeds the files of each package as a list of (file name, source) and merges them once; every caller of `std_source` keeps receiving one `&'static str`, so the backend, the comptime evaluator and the index are unchanged.
- Positions in the merged text map back to the file and line they came from: go-to-definition into a standard-library declaration opens the right file at the right line, and diagnostics inside a standard-library package name the file.
- A test fails when a `.zila` file of an embedded package directory is not in the compiler's table, so a file can never again be silently ignored.
- No language change, no change to how local packages, dependencies or the single-file `std/` libraries behave.
- Apply before `add-web-http2` (it unblocks its task 1.1).

## Capabilities

### New Capabilities
None.

### Modified Capabilities
- `package-manager`: the rule "a package is the `.zila` files directly in its directory, merged into one module" is stated to hold for the embedded standard-library packages too, with the same duplicate-declaration and `_test.zila` rules.
- `language-server`: go-to-definition into a standard-library declaration lands in the file and line of a multi-file package.

## Impact

- `src/codegen_x64.rs` (the `std_source` and `std_linux_source` tables become file lists; merging and the file map), `src/package.rs` (the merge function is shared with `merge_text`), `src/lsp/navigation.rs` (`std_file`, `std_location`).
- `tests/` socket-free tests (a package split in two files, navigation, duplicate declaration, Linux layer, table completeness), `docs/packages.html` (how packages are organized), `CHANGELOG.md`, README roadmap sentence.
- Unblocks `add-web-http2` task 1.1; `packages/web/` is not changed by this change.
