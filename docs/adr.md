# Architecture Decision Records

## Maintaining Decision Records

- *Done*: Make decisions and facts as clear, concise and specific as possible.
- *Done*: Use the active voice and declarative mood in bullets.
- *Done*: All individual records start with a level 2 heading that is short and human readible.
- *Done*: The details of decision records are plain english sentences starting with a dash and a space forming a markdown unordered list.
- *Done*: The details of decision records are prefixed with `*Proposed*: `, `*Decided*: `, `*Done*: `.
- *Done*: Facts are a decision record detail prefixed with `*Fact*: `.
- *Done*: The only identifier of decisions records is the english sentence of the level 2 title.
- *Done*: No prefixed IDs are used to identify decision records.
- *Decided*: Asked agents records agreed decisions in the canonical ADRs by default and leaves them uncommitted.
- *Decided*: Human engineers review and edit the ADRs before changes are committed to the cannonical source.
- *Decided*: State the rule, not its implementation. Keep delivery references and evidence outside the record.

## Target Platform and technologies

- *Decided*: The CLI app supports WSL and Linux as a rust binary.
- *Proposed*: Microsoft Windows is supported as a native GUI app.
- *Decided*: Git provides local persistence and SVC.
- *Decided*: Ratatui is used for the CLI Interface elements.
- *Decided*: egui is used for the Windows GUI interface. Demo projects for egui act as a reference.
- *Decided*: rusqlite will be used for persistence.
- *Proposed*: git2 will sync missing commits. libgit2 will be leveraged for version control
- *Decided*: The CLI uses Clap for command parsing and argument handling.
- *Decided*: A shared Rust core provides application logic independently of the frontends.
- *Decided*: Local persistence uses rusqlite and SQLCipher for encrypted storage.
- *Decided*: Snepit encrypts snippet contents at rest, including drafts, scratch and history. Users choose where to keep the vault; Snepit does not require a private directory. Plaintext export is an explicit, separate operation.
- *Decided*: Git2 and libgit2 provide version control capabilities.
- *Decided*: The sync engine uses Tokio and a persistent outbox to support reliable offline-first synchronisation.
- *Decided*: Reqwest provides network transport over HTTPS.
- *Decided*: Backon manages retries using exponential backoff and jitter.
- *Decided*: Reactive application state uses Tokio watch and mpsc channels.
- *Decided*: The backend API uses Axum and Tower.
- *Decided*: Backend persistence uses PostgreSQL and Git objects.
- *Decided*: Optional collaborative editing uses Automerge or Loro if collaborative requirements justify introducing CRDTs.

## Core Features

- *Decided*: The app securely manages snippets of text.
- *Decided*: The app provides tagging, nesting, sorting (by name and date), fuzzy search on snippet names, separate fuzzy search on snippet contents.

## Persistence, sync and conflicts

- *Decided*: The git integration is leveraged to accommodate disconnected operation.
- *Decided*: When the backend becomes available, the s- *Decided*: The application automatically merges non-conflicting changes using Git's three-way merge.
- *Decided*: The app automatically merges non-conflicting changes using Git's three-way merge.
- *Decided*: Structured artifacts are reconciled at the property level.
- *Decided*: The app requires user confirmation when a conflict cannot be resolved safely.
- *Decided*: Newer changes are protected from being silently overwritten by offline edits.
- *Decided*: Merge candidates are checked against the latest remote state.
- *Decided*: A merge is published only when the remote revision remains unchanged.
- *Decided*: Conflicting versions remain available until the user resolves the issue.
- *Decided*: Unresolved conflicts are retained in encrypted local storage.
- *Decided*: Unaffected artifacts continue to sync while a conflict is pending.

## Interface and editing paradigm

- *Decided*: The app uses a three-pane layout arranged from left to right.
- *Decided*: The left pane presents tag-based context filters followed by searchable snippet projects.
- *Decided*: The middle pane lists snippets with a title and a monospace code or content preview.
- *Decided*: The right pane presents the selected snippet's properties and searchable version history.
- *Decided*: Keyboard navigation follows a consistent Vim-like paradigm across all panes, editors and pickers.
- *Decided*: With the left pane focused, `a` adds a child project under the highlighted project. On “All projects”, on context rows, or in another pane, `a` captures a snippet.
- *Decided*: `enter` or `e` edits the selected snippet.
- *Decided*: `n` edits snippet or project notes.
- *Decided*: `\` toggles the scratch buffer.
- *Decided*: `v` previews the selected snippet or project.
- *Decided*: `s` sets the snippet's status.
- *Decided*: `P` pastes a copied snippet.
- *Decided*: `m` or `M` moves snippets between projects or reparents projects.
- *Decided*: `r` asks for confirmation before archiving or unarchiving the selected item. Archiving changes only its archive flag; snippets keep their project and projects keep their parent.
- *Decided*: `D` deletes the selected snippet or project following confirmation. In Snippets, `R` lists deleted snippets from encrypted history; select one, press `enter`, then `y` to recover it. If its project was deleted, recover the project first with `w` then `R`. If the project is absent from the recovery catalog, confirm recovery to Unfiled instead. In History, `R` still restores only the selected revision’s content.
- *Decided*: `b` marks individual snippets and `B` opens batch actions.
- *Decided*: `y` or the top-right `[Copy]` button copies the selected snippet's content (the displayed version in a preview). `Y` copies the visible snippet list. From the snippet list, templates with named inputs start Fill, copy & save instead; `F` explicitly reviews any template. Only confirming the rendered preview saves a new literal snippet and sends it to the clipboard.
- *Decided*: `↑` and `↓` or `j` and `k` navigate items within the active pane.
- *Decided*: `gg` and `G` navigate to the first and last items respectively.
- *Decided*: `tab` cycles through panes, while `h` and `l` move focus left and right.
- *Decided*: `1–8` switches between configured views.
- *Decided*: `w` opens the project picker and `alt+p` creates a project.
- *Decided*: Within the project picker, `a` adds a project under the active project (or at the root), `enter` opens, `e` edits and `v` previews the selected project.
- *Decided*: The project editor provides archive and restore actions.
- *Decided*: `/` searches the active pane, including projects, snippets, properties and versions.
- *Decided*: `#` filters snippets by tags.
- *Decided*: `o` changes the sort order and `C` toggles archived items. The Archived project list shows archived projects and the paths to archived projects or snippets, even when their ancestors are active. Switching views keeps the selected project if it is still listed.
- *Decided*: `S` filters snippets by state.
- *Decided*: `c` opens the context picker, while `[` and `]` select the Home and Work contexts respectively.
- *Decided*: `esc` clears active filters or marked selections.
- *Decided*: `u` and `ctrl+r` undo and redo changes in normal mode.
- *Decided*: `H` opens the selected snippet's version and activity history.
- *Decided*: Historical versions support searching, previewing, comparing and restoring content.
- *Decided*: Restoring a historical version creates a new revision without discarding subsequent history.
- *Decided*: `T` opens the theme selector and `,` opens settings.
- *Decided*: `ctrl+p` and `:` open the command palette, including backup, restore and synchronisation actions.
- *Decided*: `ctrl+l` redraws the terminal interface.
- *Decided*: `q` and `ctrl+c` quit the app from normal mode.
- *Decided*: New project and snippet forms start in Insert; opening an existing item or resuming a draft starts in Normal. `esc` leaves Insert without closing the form, `i` re-enters Insert, and `ctrl+s` saves.
- *Decided*: Snippet and notes editors use `enter` to insert a newline and `ctrl+s` to save.
- Bracketed terminal paste inserts into the focused editor field in either mode. Content, notes and scratch keep tabs, spacing and line breaks. New fields use LF; existing fields keep their uniform LF, CRLF or CR convention. Fields with mixed endings or non-displayable controls are read-only to avoid changing stored text. A paste the field cannot represent is rejected without changing it.
- *Decided*: In edit mode, `ctrl+a` selects all text in the focused field. `ctrl+z` undoes and `ctrl+y` or `ctrl+shift+z` redoes edits.
- *Decided*: Editor normal mode uses `gg` and `G` to navigate to either end, `i` to edit and `a` to append.
- *Decided*: Editor normal mode uses `u` and `ctrl+r` to undo and redo.
- *Decided*: Editor normal mode uses `y` to copy content, `d` to clear content and `esc` to return.
- *Decided*: The scratch buffer follows the EDIT, NORMAL, UNFOCUSED and CLOSED states when pressing `esc` successively.
- *Decided*: Pickers use `gg` and `G` to navigate to either end and `enter` to confirm a selection.
- *Decided*: Left clicking activates items that are not text boxes. Clicking a context or project in the left pane activates it immediately. Clicking on text fields repositions the cursor.
- *Decided*: The app preserves locally saved snippets, drafts and scratch content across sessions.
- *Decided*: Keyboard shortcuts remain consistent across the egui and Ratatui interfaces wherever practical.
- *Decided*: `ctrl+a` selects all text in edit mode.
