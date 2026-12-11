# Snepit

Snepit keeps code snippets, commands, and frequently used text in a local, passphrase-encrypted vault. Find a snippet by title, content, or tag, copy it, and get back to your work. The Windows desktop app and the terminal app open the same vault format. Neither needs an account or a server.

## Install

**Windows (x64).** If you have the portable `snepit-windows-x64.zip`, extract the whole ZIP to a folder and run `snepit-desktop.exe`. Keep the DLLs next to the executable. The ZIP contains the desktop app; to get the terminal app as well, build from source:

1. Install [MSYS2](https://www.msys2.org/). In its UCRT64 terminal, install the build tools:
   ```sh
   pacman -S --needed mingw-w64-ucrt-x86_64-rust mingw-w64-ucrt-x86_64-gcc mingw-w64-ucrt-x86_64-openssl
   ```
2. Download or clone this repository. From its folder in **PowerShell**, run:
   ```powershell
   powershell -ExecutionPolicy Bypass -File .\scripts\build-windows.ps1
   ```
3. Open `target\snepit-windows-x64.zip` for the portable desktop app, or run `snepit.exe` from `target\x86_64-pc-windows-gnu\release\` for the terminal app. No Visual Studio installation is needed.

**Linux or WSL (terminal).** Install [stable Rust](https://rustup.rs/) and the native build tools (on Debian or Ubuntu: `sudo apt install build-essential pkg-config perl libssl-dev`). From a downloaded or cloned copy of this repository, run:

```sh
cargo install --locked --path . --bin snepit
```

## Open your first vault

- **Desktop:** Choose **Create new vault**, accept the suggested directory or choose a new one, then enter and confirm a passphrase of at least 12 characters. Click **Create and open**. Next time, choose **Unlock existing**.
- **Terminal:** Run `snepit init` once, then `snepit` to unlock it. In PowerShell, use `.\snepit.exe init` and `.\snepit.exe` from the executable’s folder. If you already created the vault in Desktop, skip `init`. Use `--vault <directory>` if you chose a non-default location.

Keep your passphrase somewhere safe: **it cannot be recovered**. Close one interface before opening the same vault in the other.

## Desktop

![Snepit desktop with projects on the left, five example snippets in the middle, and the selected Python snippet’s properties and revisions on the right](docs/images/desktop.png)

Click **+ Capture**, give the snippet a title, paste the text into **Content**, and press **Ctrl+S**. Later, type a few words in **Find title** or **Find content**. Click the copy icon beside the matching snippet to put its body on the clipboard. On Windows, **Shift+T** can type it into the previous window instead, after you confirm.

Right-click **All projects** to create a project, or a project to add a child. Tags let the same snippet appear in more than one context: for example, a snippet tagged `work` appears when you select **Work**. For all keyboard controls, open **Help → Shortcuts**.

## Terminal

![Snepit terminal showing the same five snippets, with Count words in a file selected and its history on the right](docs/images/tui.png)

| To… | From the main screen |
| --- | --- |
| Capture a snippet | In the Snippets pane, press `a`. Use `Tab` to move between fields and `Ctrl+S` to save. |
| Find and copy | In Snippets, `/` searches titles, `f` searches content, and `#` filters by tag. Select a match with `↑` or `↓` and press `y` to copy. Your terminal must allow OSC 52 clipboard access. |
| Edit a snippet | Press `Enter` on it, then `i` to insert text. Save with `Ctrl+S`. |
| Switch projects | Press `w` to open the project picker. Use `Alt+p` to create a project. |
| Inspect an older version | Press `H` to focus history. Select a revision, then `v` to preview, `x` to compare, or `R` to restore its content as a **new** revision. |
| Navigate or leave | `Tab` cycles panes, `?` shows keyboard help, and `q` quits from the main screen. |

## Templates, backups, and sync

- **Reuse text that changes.** Enable **Template** on a snippet (`Ctrl+t` in the terminal editor). For example, `Meeting notes — {{ today }}` copies with today’s date; the saved template stays unchanged. Templates can also include other snippets or ask for values. See **Help → Snippet templates** on Desktop or `?` in the terminal.
- **Back up the vault.** Close Snepit and copy the entire vault directory, including its history. To restore, open that copy with the same passphrase. Desktop’s **File → Export vault…** is different: it writes the current saved items to an **unencrypted** Git repository, not a backup of your history.
- **Sync is optional.** To use a Snepit mirror, start each device with a copy of the same closed vault. Open **File → Sync settings…** on Desktop or press `,` in the terminal, then enter the mirror URL and its bearer token (not your vault passphrase). Choose **Disconnect** to return to local-only use. To host your own mirror, follow the steps below.

## Install the sync backend on a Linux server

Install [Docker Engine and the Compose plugin](https://docs.docker.com/engine/install/) on the server. From a copy of this repository, run:

```sh
docker compose up -d --build --wait
```

This starts a mirror for **one vault**, creates a private PostgreSQL database, and generates a bearer token. To get the token, run `docker compose exec mirror cat /var/lib/snepit/token` in a trusted terminal. Anyone with it can read and write the mirror; the server never needs your vault passphrase.

**Try it over SSH.** By default, the mirror is only published on the server’s loopback address. On your own computer, open a tunnel and leave it running (replace `user@server` with your SSH login):

```sh
ssh -N -L 127.0.0.1:8765:127.0.0.1:8765 user@server
```

In Snepit’s **Sync settings**, enter `http://127.0.0.1:8765` and the token. Start other devices from copies of the same closed vault, not separately initialized vaults.

**Use HTTPS instead of a tunnel.** Point a DNS name at the server and allow inbound TCP ports 80 and 443. Add these two lines to `.env` beside `compose.yaml`, replacing the example hostname:

```dotenv
COMPOSE_PROFILES=https
SNEPIT_DOMAIN=sync.example.com
```

Run `docker compose up -d --wait` again. The included Caddy proxy obtains a TLS certificate. Connect each device to `https://sync.example.com` with the same token. If you already run an HTTPS proxy, skip the profile and forward your hostname to `127.0.0.1:8765` instead.

**Check the mirror.** Run `docker compose ps`: both `db` and `mirror` should show `(healthy)`, and only `mirror` should publish a port (`127.0.0.1:8765`). On the server, `curl -s -o /dev/null -w '%{http_code}\n' http://127.0.0.1:8765/head` should return `401` without a token. The mirror’s health check tests the same endpoint with the token. If startup fails, check `docker compose logs mirror db`.

**Check a sync round trip.** On a disposable mirror, connect two copies of the same vault. Save a snippet in the first, wait for it to appear in the second, then edit it there. Check that the edit appears in the first copy and that the previous version is still in its history.

**Stop and restart.** Run `docker compose down`, then `docker compose up -d --wait` from the same directory with the same Compose project name. The named volumes keep the history and token; clients can reconnect without changing their settings. **Do not add `-v`** unless you intend to erase them.
