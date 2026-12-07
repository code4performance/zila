## MODIFIED Requirements

### Requirement: Navigation
The server SHALL answer `textDocument/definition` with the declaration of the symbol under the cursor (including standard-library and other-package declarations), `textDocument/references` with every use in the package, `textDocument/documentSymbol` and `workspace/symbol` with the declarations of a file or package, and `textDocument/rename` with the edits that rename a symbol everywhere in the package, or an error when the new name clashes or the symbol is declared outside the package. For a declaration in a standard-library package of several files, the definition SHALL be the file that declares it and the line within that file.

#### Scenario: Definition
- **WHEN** go to definition is used on a call of a function declared in another file
- **THEN** the location of that declaration is returned

#### Scenario: Rename clash
- **WHEN** a symbol is renamed to a name already declared in the same scope
- **THEN** the request fails with a message and no edits are made

#### Scenario: Definition into the second file of a standard-library package
- **WHEN** the cursor is on a name declared in the second file of a multi-file standard-library package
- **THEN** the definition is that file, at the line of the declaration in that file
