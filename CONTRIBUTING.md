# Contributing to Nostavio

Bug reports and ideas are welcome: open an
[issue](https://github.com/kevincui1034/nostavio/issues). If you would like to send a pull request,
please open an issue first so the change can be discussed.

Please do not report security problems in a public issue. See [SECURITY.md](SECURITY.md).

Nostavio is an early beta for Windows. A macOS port has been started and is not finished.

## What is in this repository

Everything the desktop app is made of, under [`desktop/`](desktop/):

| Path | What |
|---|---|
| `desktop/crates/nv-host` | `nostavio-host`, the background program that does the work |
| `desktop/crates/nv-shell` | `nostavio`, the window (Tauri 2) |
| `desktop/ui` | the window's interface (React 19, TypeScript) |
| `desktop/crates/nv-core` | types and the rules engine |
| `desktop/crates/nv-store` | the local SQLite database |
| `desktop/crates/nv-feed` | Greenhouse, Lever and Ashby job board clients |
| `desktop/crates/nv-import` | readers for résumés, projects and past applications |
| `desktop/crates/nv-render` | résumé and cover letter to PDF |
| `desktop/crates/nv-agent` | running the agent tools, and the chat |
| `desktop/crates/nv-browser` | the browser: form filling and the submit gate |
| `desktop/crates/nv-proto` | the protocol between the window and the host |
| `desktop/skill` | the instructions the agent follows on application portals |
| `desktop/fixtures` | fictional test data and local replicas of application forms |

The developer notes are in [`desktop/README.md`](desktop/README.md) (long, and written as a working
log) and [`desktop/ui/README.md`](desktop/ui/README.md).

## Build from source

You need Windows 10 or 11, [Rust](https://rustup.rs) (stable, MSVC; `desktop/rust-toolchain.toml`
selects the toolchain), Node.js 22 and Git. Tests that drive a browser use Chrome and skip
themselves when it is not installed.

```sh
cd desktop
(cd ui && npm install && npm run build)   # the window embeds ui/dist, so build the UI first
cargo build --workspace                   # target/debug/nostavio.exe and nostavio-host.exe
cargo test --workspace
```

## Run it without touching anything real

```sh
target/debug/nostavio --demo              # the window on fictional data, no host
```

A plain `target/debug/nostavio` is the real app: it uses your real data folder, real job boards
and your own agent account. To exercise the whole pipeline safely, use the sandbox (local replica
forms, a separate data folder) described under "Run" in [`desktop/README.md`](desktop/README.md).

The interface also runs in a plain browser on the same fictional data, which is how the
screenshots in the [README](README.md) were taken:

```sh
cd desktop/ui
npm install
npm run dev                               # http://localhost:1420/?demo
```

The flags that put the demo into a particular state are listed under "Mock state flags" in
[`desktop/ui/README.md`](desktop/ui/README.md).

## Checks

Run these before you send a change:

```sh
cd desktop
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
(cd ui && npm run typecheck && npm run lint && npm test)
```

Use fictional data only in tests, fixtures and examples: no real names, résumés, answers or
credentials.

## Packaging

The installer is built with `desktop\tools\package-windows.ps1`; see "Packaging" in
[`desktop/README.md`](desktop/README.md).

## Licence

Nostavio is published under the [GNU Affero General Public License, version 3](LICENSE).
Third-party material keeps its own licence: the résumé template in `desktop/templates` is based on
Jake Gutierrez's résumé template (MIT), and the bundled fonts carry their licence files beside them
(SIL Open Font License, GUST Font License).
