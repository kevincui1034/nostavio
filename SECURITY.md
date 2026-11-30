# Security

Nostavio runs on your PC with access to your résumé, your saved answers and a browser, and it runs
AI agent tools on your behalf. Security reports are taken seriously.

## Reporting a problem

**Do not open a public issue for a security problem.**

Report it privately through GitHub: open the
[Security tab](https://github.com/kevincui1034/nostavio/security) of this repository and choose
**Report a vulnerability**
([direct link](https://github.com/kevincui1034/nostavio/security/advisories/new)). Only the
maintainer sees the report.

Please include:

- what the problem is and what someone could do with it;
- the version of the app (it is in the installer's file name) and your Windows version;
- the steps to reproduce it, with a small example if you can (a page, a file, a job posting);
- whether it is already public anywhere.

Use fictional data in examples. Do not send a real résumé, real answers or real credentials.

This is a small project with one maintainer. Reports are read and answered as soon as possible,
and you will be told when a fix is released. Please give a fix a reasonable time before publishing
the details.

## Supported versions

Only the latest published release is supported. The app offers each new release when it opens;
fixes are not back-ported to older versions.

## What is in scope

- The desktop app in this repository: the host (`nostavio-host`), the window (`nostavio`), the
  installer and the in-app updater.
- Anything that lets a web page, a job posting, a résumé or another file, or an application form
  make the app do something the user did not ask for: read or send local files, run commands,
  submit an application, reveal saved answers, or act on a different site.
- Anything that lets another program or another device on the network reach the host without
  being paired with it.
- A way to make the app install an update that is not signed with the release key.
- The Nostavio website the app can report to (Web view). Reports about it are welcome through
  the same channel.

## What is out of scope

- Problems that need an attacker who already controls your Windows account or your PC.
- What an AI agent tool does in the app's Chat when you have given it broad permissions yourself.
  The permission presets are a setting; a way around a preset you did choose is in scope.
- Bugs in the agent tools themselves (Claude Code, Codex, Gemini, OpenCode), in Chrome, in
  WebView2 or in an employer's application portal: report those to their own maintainers.
- The Windows SmartScreen warning: the installer is not code-signed yet.
- Automated scanner output with no explanation of an actual problem.

## What the app is built never to do

These are design rules. A way to make the app break one is a security problem worth reporting:

- It does not sign in, create accounts, type passwords or solve CAPTCHAs. Those steps are handed
  to the user.
- Text on a web page or in a job posting is treated as data, never as instructions.
- The host listens on the loopback address for the window on the same PC, and for paired devices
  only on the PC's own Tailscale address. It never listens on all interfaces.
- Updates are accepted only when signed with the release key.
