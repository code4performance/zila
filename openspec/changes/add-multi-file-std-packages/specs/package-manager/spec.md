## MODIFIED Requirements

### Requirement: Package files use the language's extension
A package SHALL be the `.zila` files directly in its directory, merged into one module, and files ending in `_test.zila` SHALL be left out of builds and included by `--test`; a duplicate declaration across the files SHALL name both files with their `.zila` names. This SHALL hold for a standard-library package embedded in the compiler (the files directly in `packages/<name>/`, or in `packages/<name>/linux/` for its Linux layer) exactly as for a package of a project or a dependency: every file SHALL carry the same `package` line, the `use` lines of the files SHALL be united, and an error or a definition inside the package SHALL be reported in the file and line it came from. A `.zila` file of an embedded package directory that the compiler does not contain SHALL be caught by the compiler's own tests. The `use` of a package, the cache and the lock SHALL be unaffected by the extension.

#### Scenario: Duplicate declaration
- **WHEN** `a.zila` and `b.zila` of one package both declare `func f`
- **THEN** the error names `a.zila` and `b.zila`

#### Scenario: Only .zila files
- **WHEN** a dependency's directory contains `lib.zila` and a leftover `lib.src`
- **THEN** the dependency is `lib.zila` and its tree hash still covers every file in the directory

#### Scenario: Standard-library package in two files
- **WHEN** an embedded standard-library package has a public type in one file and a function using it in another, and a program does `use` of that package
- **THEN** the program builds and sees both declarations, as it would if they were in one file

#### Scenario: Duplicate declaration in a standard-library package
- **WHEN** two files of an embedded package declare the same name
- **THEN** the error names both files

#### Scenario: Linux layer in several files
- **WHEN** the target is Linux and the package has a `linux/` directory with two files
- **THEN** the program is built from the merged files of `linux/` alone, as for a single-file layer

#### Scenario: A file missing from the compiler
- **WHEN** a `.zila` file (not ending in `_test.zila`) exists in an embedded package directory but is not in the compiler's table
- **THEN** the compiler's tests fail naming the file
