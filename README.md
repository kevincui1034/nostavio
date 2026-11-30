# Nostavio

Nostavio is a Windows app that applies for jobs from your own PC and shows its work. It finds
openings on public job boards, tailors your résumé and cover letter to each posting, fills in the
application form in a browser on your PC, and keeps track of what happened afterwards.

It is free and open source. It runs on your computer, on your own accounts:

- **Your data stays on your PC.** Résumés, answers, applications and notes live in a local folder
  (`%LOCALAPPDATA%\Nostavio`). There is no Nostavio account to create to use the app.
- **Your own AI agent.** Nostavio uses an agent command-line tool you already have installed and
  signed in to (Claude Code, Codex, Gemini or OpenCode). Most of the work is done by ordinary code;
  the agent is asked only for small tasks, to keep token use low.
- **You stay in charge.** The app never signs in for you, creates accounts, types passwords or
  solves CAPTCHAs: those steps are handed to you. Whether answers and applications wait for you or
  go ahead on their own is a setting, and the first run on a new employer's portal is supervised.

> **Status: early beta, Windows only.** Version 0.1. Things will change and break. A macOS port has
> been started and is not finished.

## Install

Download the latest `Nostavio_<version>_x64-setup.exe` from
[Releases](https://github.com/kevincui1034/nostavio/releases) and run it. It installs for the
current user and needs no administrator rights.

The installer is not code-signed yet, so Windows SmartScreen will warn about an unknown publisher
(More info › Run anyway). If you would rather not trust a download, build it yourself from this
repository.

The app updates itself: when a new release is published here, it offers the update the next time it
opens. Updates are signed, and the app refuses one that is not signed with the release key.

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

**Web view (optional).** Off by default. It lets you check your applications from a browser by
signing in on the Nostavio website; when you turn it on, your PC reports the status of your
applications there. The app works fully without it.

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

Try it without touching anything real:

```sh
target/debug/nostavio --demo              # the window on fictional data, no host
```

A plain `target/debug/nostavio` is the real app: it uses your real data folder, real job boards
and your own agent account. To exercise the whole pipeline safely, use the sandbox (local replica
forms, a separate data folder) described under "Run" in [`desktop/README.md`](desktop/README.md).

The installer is built with `desktop\tools\package-windows.ps1`; see "Packaging" in the developer
notes.

## Contributing

Bug reports and ideas are welcome: open an
[issue](https://github.com/kevincui1034/nostavio/issues). If you would like to send a pull request,
please open an issue first so the change can be discussed.

## Security

Please do not report security problems in a public issue. See [SECURITY.md](SECURITY.md).

## Licence

Copyright © 2026 the Nostavio authors.

Nostavio is free software: you can redistribute it and/or modify it under the terms of the
[GNU Affero General Public License, version 3](LICENSE) as published by the Free Software
Foundation. It is distributed in the hope that it will be useful, but **without any warranty**;
see the licence for details.

Third-party material keeps its own licence: the résumé template in `desktop/templates` is based on
Jake Gutierrez's résumé template (MIT), and the bundled fonts carry their licence files beside them
(SIL Open Font License, GUST Font License).
