# ssh-link

项目现在是**两个独立目标**，请按需选用：

| 目标 | 用途 | 代码 | 安装包 |
| --- | --- | --- | --- |
| **桌面端（原生）** | Windows / Linux 桌面客户端，**不使用 webview** | `apps/native`（egui）+ `crates/core` | Windows `setup.exe`（x64 / ARM64）、Linux `.deb`（amd64 / arm64） |
| **Web 版（HTML）** | 浏览器 / **Docker 部署** | `src`（React + xterm.js） | `ssh-link-web.tar.gz`（Docker 用静态前端） |

> **桌面端只发布原生版本**：不再提供 Tauri/webview 桌面安装包；桌面的安装包安装的是
> `apps/native` 编译出的原生程序本体，安装后不含任何 webview 运行时。
>
> 两者共用 `crates/core`：同一份 `hosts.enc`、主密码与设置，可混用。
> 桌面端的界面、终端、SFTP、系统监控、隧道、录屏、ADB、MCP 都在原生代码里；
> `src/` 下的 HTML 前端只服务于 Web 版与 Docker。

> ⚠️ **Docker 部署现状**：`Dockerfile` 目前只构建并托管 HTML 前端（静态）。
> 真正可用的 Web 版还需要一个 HTTP 后端来替代 Tauri 的 `invoke` 命令
> （连接、SFTP、指标等），这部分尚未实现。

---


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

- Host profiles are stored as JSON in the OS application-data directory.
  Passwords saved in a profile are stored in that file; use a keyring-backed
  store for production hardening (planned).
- Server host keys are accepted on first connect (TOFU) but not yet pinned in a
  `known_hosts` file — pinning is the planned follow-up.
- The repository secret (`security/github_token`) is **never** committed; it is
  ignored via `.gitignore`. CI references the token only by name
  (`${{ secrets.github_token }}`).

## License

MIT — see [LICENSE](LICENSE).
