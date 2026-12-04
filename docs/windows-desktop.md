# Windows desktop

The `snepit-desktop` binary is an egui frontend to the same `Vault`, `Collection` and queries as the terminal app. Saves append SQLCipher-encrypted snapshots to the bare Git repository; there is no desktop-specific database, settings file containing snippets, or network service. Test with a **new disposable vault**, not your only copy of a CLI vault. Never access a live vault from WSL and Windows at the same time (different OS locks).

## Build and run on Windows x64

Open an up-to-date **MSYS2 UCRT64** shell in the repository root. Install the compiler and native dependencies once with `pacman`. Rustup, Visual Studio and PowerShell scripts are not required. The x64 Windows GNU build compiles SQLCipher but links to MSYS2’s prebuilt OpenSSL `libcrypto` DLL.

```bash
pacman -S --needed mingw-w64-ucrt-x86_64-{rust,gcc,openssl}
export X86_64_PC_WINDOWS_GNU_OPENSSL_DIR="$(cygpath -am /ucrt64)"  # optional for C:\msys64
flags=(--locked --target x86_64-pc-windows-gnu --no-default-features --features desktop)
cargo build "${flags[@]}" --bin snepit-desktop
cargo test "${flags[@]}"
./target/x86_64-pc-windows-gnu/debug/snepit-desktop.exe
```

To run outside UCRT64, package the executable with its runtime DLLs: `bash scripts/package-windows.sh debug`. Extract `target/snepit-windows-x64.zip` and launch `snepit-desktop.exe` from the extracted folder. For an optimized build, add `--release` to the Cargo commands and pass `release` to the packaging script. CI uses this release workflow.

## First test (about five minutes)

1. Select **Create new vault**. Enter an unused absolute directory such as `%LOCALAPPDATA%\Snepit\pilot.git` (use the expanded path shown in the form). Confirm a test passphrase of at least 12 characters. **Unlock existing** never initializes a missing vault.
2. In the left pane, add a project; select it, then add a child. Select the child and **Work**. Click **+ Capture**, enter a title, paste multiline code and tags (keep `work`), then **Ctrl+S**. The list should show the snippet; the right pane should show its nested project path.
3. Try separate subsequence searches for title and content, then switch between Home and Work. Clear the searches. Copy the selected content into a disposable editor and check its whitespace. Copy writes to the system clipboard, which Windows may retain.
4. Open **Edit**, press **i**, change a line, then **Esc** twice to park the draft. Close and reopen the app, unlock the same path, **Resume**, and save. **Show revisions** should list both saves; click the older one to read or copy the old body without changing the current snippet.
5. Archive the snippet, toggle **Archived**, then restore it. With the vault still open, try opening the same path in another desktop instance: it must refuse. Close the first instance, try a wrong passphrase, then the correct one; verify the saved snippet is still there.

With no text field focused: `j`/`k` or arrows select snippets, `e`/Enter edits, `y` copies, and `a` captures (adds a child after selecting a sidebar project). New forms open in Insert, existing items and resumed drafts in Normal. Closing an editor with changed fields parks the changes in encrypted storage. Exit the application to release its vault session.

## Storage requirements

Use a private directory on a fixed local NTFS drive. The backend checks the volume and directory permissions directly through Windows APIs. It rejects reparse points and unsupported ACLs, rather than silently weakening permissions. The vault directory and its immediate parent must have inheritable private permissions limited to your account, SYSTEM and Administrators (inherit-only CREATOR OWNER is also accepted). If the check fails, choose a dedicated private directory in your profile; **do not change the ACL of your entire profile**.

Initialization stages beside the destination and never replaces an existing vault. The empty `snepit-session.lock` file is intentional: exclusivity is enforced by Windows while the handle is open, not by the presence of the file. Don't delete it to try to unlock a vault. To back up, close all sessions and copy the entire vault directory to private storage.

## Deliberately outside this checkpoint

The pilot covers nested project creation/editing, contexts, tags, name/date sorting, title/content search, capture/edit/park/resume, copy, archive, and searchable read-only version previews. It doesn't yet expose scratch, status changes, moves, batch actions, delete/recovery, revision comparison/restore, session undo/redo, the full pane/picker key map or sync. Existing unsupported metadata and scratch content remain in the shared vault.
