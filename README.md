# ssh-link

A cross-platform SSH connection manager and terminal, built with **Rust** and
**Tauri**. Manage saved hosts, connect with password / private-key / ssh-agent
authentication, and work in a real terminal (powered by
[xterm.js](https://xtermjs.org) on the frontend and
[russh](https://github.com/warp-tech/russh) on the backend).

> ⚠️ **Screenshot reference**: the requested UI screenshot could not be read by
> the model used for this session (images are not supported). The layout below
> is a standard SSH-client layout (sidebar + tabs + terminal + status bar) and is
> easy to adjust — see [Layout](#layout).

## Features

- **Host management** — add, edit, delete, group and search saved connections.
- **Authentication** — password, private key (with optional passphrase), or
  `ssh-agent` (Pageant on Windows).
- **Terminal** — full PTY with `xterm-256color`, live resize (SIGWINCH),
  scrollback, and a GitHub-dark color theme.
- **Multi-session** — multiple concurrent connections in tabs.
- **Import / export** — host profiles as JSON.
- **Cross-platform** — Windows, macOS and Linux from a single Rust codebase.
- **CI builds** — GitHub Actions builds and bundles every platform and creates
  GitHub releases from `v*` tags.

## Layout

```
┌──────────────┬────────────────────────────────────────┐
│  ⚡ ssh-link │  [ tab ] [ tab ] [ tab ]                │
│  + New conn. ├────────────────────────────────────────┤
│ ┌──────────┐ │                                        │
│ │ Search   │ │                                        │
│ └──────────┘ │             terminal                   │
│  Group A     │           (xterm.js)                   │
│   🖥 prod    │                                        │
│   🖥 staging │                                        │
│  Group B     │                                        │
│   🖥 db      │                                        │
│              ├────────────────────────────────────────┤
│ [Import][Exp]│ connected · root@host:22 · xterm-256color│
└──────────────┴────────────────────────────────────────┘
```

## Architecture

```
src/                 React + TypeScript frontend (Vite)
src-tauri/           Tauri 2 shell (desktop window, commands, event bridge)
crates/core/         UI-agnostic core library
  ├── models.rs      HostConfig, AuthMethod, SessionInfo
  ├── store.rs       JSON persistence of saved hosts
  ├── ssh/           russh client (connect, authenticate, PTY)
  └── session.rs     session registry + event stream
```

The core library is a plain Rust crate with no UI dependency. The Tauri shell
wires `invoke` commands to it and forwards `SessionEvent`s to the webview.

### Terminal data flow

```
keystrokes ──► invoke("session_write") ──► mpsc ──► russh channel.data_bytes()
xterm.js ◄── "session:data" event ◄── mpsc ◄── russh Handler::data()
```

## Prerequisites

- [Rust](https://rustup.rs) (stable)
- [Node.js](https://nodejs.org) 20+ and [pnpm](https://pnpm.io)
- Platform build dependencies (see
  [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/))

## Development

```bash
pnpm install
pnpm tauri dev
```

## Building

```bash
pnpm install
pnpm tauri build
```

Bundles land in `src-tauri/target/release/bundle/`.

## Testing

```bash
cargo test -p ssh-link-core
pnpm build   # frontend typecheck + production build
```

## Security notes

- Host profiles are stored in `hosts.enc` in the data directory, encrypted with
  AES-256-GCM under a key derived from the master password (at least 8
  characters, PBKDF2-HMAC-SHA256). Data files are written atomically and are
  readable by their owner only; the lock button in the title bar asks for the
  password again.
- Command history, quick commands and the send-panel pages are stored in the
  same encrypted file (not in browser localStorage), and are dropped from
  memory when the app locks. Settings offer an idle auto-lock (15 minutes by
  default, 0 disables it); a minimised window does not count as idle.
- Server host keys are verified against the standard OpenSSH
  `~/.ssh/known_hosts`. The first connection records the key (TOFU) and shows
  its SHA-256 fingerprint; later connections must match it, otherwise the
  connection is rejected with both fingerprints. Stale entries can be removed
  with `ssh-keygen -R host` (or `ssh-keygen -R '[host]:port'`). Wildcard and
  hashed entries and `@revoked` markers are honoured.
- The built-in MCP server listens on 127.0.0.1 only and needs a token issued in
  the settings. A command the rules call risky runs only after the user approves
  it in a dialog inside ssh-link; the AI client has no parameter to approve
  anything itself. Base64/hex payloads handed to a decoder (`base64 -d`,
  `xxd -r`) are decoded and screened again (nested encoding up to two levels),
  but the rules are still a safety net, not a security boundary; the output
  redaction is best effort too.
- `ssh://` and `ssh-link://` links can be opened by any web page, so a link never
  connects silently: ssh-link asks first and always shows the real `user@host`
  in the tab, whatever label the link carries.
- Credentials are never kept in the repository tree. CI reads its token from
  GitHub Actions secrets (`${{ secrets.github_token }}`); local git
  credentials are kept out of version control in the repository-local
  `.git/credentials` (mode 0600), used through a repository-local
  `credential.helper` — no global credential file is needed.

## License

MIT — see [LICENSE](LICENSE).
