pub const HELP: &str = "\
NAVIGATE     Tab or h/l focus panes  •  j/k or ↑/↓ move  •  gg/G first/last
             Enter activates a context/project, edits a snippet or previews a revision.
             Click a context or project in the left pane to activate it.
             Left drag highlights visible text; release to copy.
             Hover and wheel do nothing. Use the keyboard to scroll.
CAPTURE      a adds a child project on a focused sidebar project row, or a snippet elsewhere.
             w then a (or Alt+p) adds a project under the active project, or at the root.
MANAGE       e edit  •  n notes  •  v preview  •  s status  •  m/M move/reparent
             r confirm archive/unarchive (also in the project editor)  •  C archived view
             b mark/unmark snippet  •  Ctrl+a mark all visible  •  Esc clear marks
             m move marked snippets (or current snippet if none marked)  •  B delete marked
             D delete with confirmation (projects include all subprojects and snippets)
             R in Snippets lists deleted snippets; Enter then y recovers the selected one
             w then R lists deleted projects; Enter and y recover a project and its contents
CLIPBOARD    Click [Copy] or press y for the selected snippet body or open preview.
             Y copy visible titles  •  P duplicate last copied snippet
             Terminal clipboard uses OSC 52; enable it in your terminal if needed.
TEMPLATES    Press i to copy the selected snippet UUID. In another snippet, toggle Template with Ctrl+t and write:
             Before {% include \"cc22af8a-a8b3-4152-955e-290dfc853f41\" %} after
             y or [Copy] expands nested includes; editors and previews show source.
             Copy skips {{ tab() }} and {{ enter() }}. Windows desktop Shift+T presses those keys instead.
             Revision copies use historical source and current referenced snippets.
             {{ now }} and {{ today }} use local time. {% let name = \"value\" %}{{ name }} inserts a local constant.
             From the list, y or [Copy] prompts for named inputs. F opens Fill, copy & save for any template.
             Enter accepts each answer or its default. Review the preview and title, then Enter saves and copies.
             Esc cancels without writing or copying. With Template off, copy is literal.
             Missing IDs and cycles cancel the copy. P duplicates the original source.
SEARCH       / search focused pane (projects, titles, properties + history)
             f search snippet body  •  # tags (all)  •  S status  •  o sort  •  Esc reset
SCOPES       w project picker (a add, e edit, v preview)  •  c contexts (a add, e edit)
             [ Home  •  ] Work. Contexts match all their tags; filters combine.
             Pickers: / search, Enter leaves search then Enter selects.
HISTORY      H focus history  •  Enter/v preview  •  x compare with current  •  R restore body
             Restore appends a revision; delete is not a secure erase of history.
EDITOR       New projects and snippets start in Insert; existing items open in Normal.
             i insert  •  a append  •  Tab/Shift+Tab fields  •  Ctrl+s save
             Esc exits insert; Esc in normal parks item changes. U resume, X discard.
             Ctrl+x twice closes without saving (does not discard a parked draft).
             Bracketed paste inserts literally in either mode. Use Content or Notes for code.
             For exact multiline paste, your terminal must support bracketed paste.
             Insert: Ctrl+a select entire field; Enter newline; Ctrl+z/y undo/redo.
             Normal: u/Ctrl+r undo/redo, y copy field, d clear.
SCRATCH      \\ focus scratch  •  Ctrl+s save  •  Esc normal, save/unfocus, then close.
SYNC         , opens sync settings for this vault. Connect to a mirror or switch to local-only.
MERGE        I merge from another copy of this vault. Review before applying; d defer, Esc cancel.
GENERAL      u undo / Ctrl+r redo session changes (adds history)
             ? help  •  T cycle theme (Terminal / Lagoon / Plum / Tokyo Night)  •  Ctrl+l redraw  •  q or Ctrl+c quit (main screen)
";
