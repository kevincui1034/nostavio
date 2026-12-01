<h1 align="center">
  <a href="https://nostavio.com"><img src="desktop/crates/nv-shell/icons/128x128.png" alt="Nostavio app icon" width="64" valign="middle" /></a> Nostavio
</h1>

<p align="center">
  <a href="https://github.com/kevincui1034/nostavio"><img src="https://img.shields.io/github/stars/kevincui1034/nostavio?style=flat" alt="GitHub stars" /></a>
  <a href="https://github.com/kevincui1034/nostavio/releases"><img src="https://img.shields.io/github/v/release/kevincui1034/nostavio?style=flat" alt="Latest release" /></a>
  <a href="https://github.com/kevincui1034/nostavio/releases"><img src="https://img.shields.io/github/downloads/kevincui1034/nostavio/total?style=flat" alt="Total downloads across all releases" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/licence-AGPL--3.0-blue?style=flat" alt="Licence: AGPL-3.0" /></a>
  <img src="https://img.shields.io/badge/platform-Windows-0078D4?style=flat" alt="Platform: Windows" />
</p>

<h2 align="center">Applies for jobs from your own PC, and shows its work.</h2>

<p align="center">
  Free and open source. Nostavio finds openings on public job boards, tailors your résumé and cover letter to each posting, fills in the application form in a browser on your PC, and keeps track of what happened afterwards. It runs on your own AI agent, and your data stays on your PC.
</p>

<h3 align="center"><a href="https://nostavio.com/download"><ins>Download for Windows</ins></a> &nbsp;·&nbsp; <a href="https://nostavio.com/demo"><ins>Try the demo in your browser</ins></a></h3>

<p align="center">
  <sub>Early beta, Windows only. Things will change and break. A macOS port has been started and is not finished.</sub>
</p>

<p align="center">
  <picture><source srcset="assets/readme-hero.webp" type="image/webp"><img src="assets/readme-hero.poster.jpg" alt="Nostavio's Home view on fictional demo data settles in with seven things that need the user; the pointer presses Review and submit on one application, its page opens ready to send, and back on Home a card shows where the user left off" width="960" /></picture>
</p>

## Features

<table>
<tr>
<td width="50%" valign="middle">

### Jobs that fit

Nostavio reads the public job boards of the companies you choose (Greenhouse, Lever and Ashby) and ranks each opening against your skills and what you are looking for. Filter by work mode, level, pay and more, or paste a link to a posting you found yourself.

</td>
<td width="50%">
  <picture><source srcset="assets/readme-features/jobs.webp" type="image/webp"><img src="assets/readme-features/jobs.poster.jpg" alt="The Jobs view: the pointer scrolls the list of matched jobs, filters it to remote roles, opens a job to read the role and the skills it asks for, then goes back and clears the filter" width="100%" /></picture>
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### One deck for every application

The deck shows each application as it moves through Read, Tailor, Fill and Submit, and marks the ones that are waiting for you. Search the list, filter it by status or outcome, and export it as a CSV file.

</td>
<td width="50%">
  <picture><source srcset="assets/readme-features/deck.webp" type="image/webp"><img src="assets/readme-features/deck.poster.jpg" alt="The deck: the pointer drags the round chart of applications to turn it while one application moves to Needs you, then opens another as it is sent, sees its proof of submission, and returns to the chart" width="100%" /></picture>
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### A résumé tailored to each posting

Each application gets a résumé built from the experience and skills in your own file, arranged for the posting's keywords and rendered to PDF. A new version is shown beside your original, with the changes marked, for you to approve.

</td>
<td width="50%">
  <picture><source srcset="assets/readme-features/resume.webp" type="image/webp"><img src="assets/readme-features/resume.poster.jpg" alt="An application's Résumé sheet: the pointer drags the compare handle across a fictional person's tailored résumé to show the original, drags it back, then presses Approve and the application moves on to filling the form" width="100%" /></picture>
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### Forms filled in, questions asked

Nostavio fills in the application form in Chrome on your PC from your profile and saved answers, and shows where each answer came from. When a form asks something it cannot answer, it asks you, and can remember your answer for every application.

</td>
<td width="50%">
  <picture><source srcset="assets/readme-features/answers.webp" type="image/webp"><img src="assets/readme-features/answers.poster.jpg" alt="An application waiting on one question, When could you start?: the pointer switches Remember this off and on, sends the suggested answer, and the answer appears in the Answers sheet as the application carries on" width="100%" /></picture>
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### You approve before it sends

By default every application stops at Ready to send until you approve it, and the log shows what was done to get there. Nostavio never signs in for you, creates accounts, types passwords or solves CAPTCHAs: those steps are handed to you.

</td>
<td width="50%">
  <picture><source srcset="assets/readme-features/approve.webp" type="image/webp"><img src="assets/readme-features/approve.poster.jpg" alt="An application marked Ready to send: the pointer passes over the log of what was done, presses Approve and submit, the application is sent, and its proof of submission with a confirmation number comes to the front" width="100%" /></picture>
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### Proof, then follow-up

Once an application is sent, Nostavio keeps the confirmation number, the confirmation page it captured, and a record of what was sent. Record interviews, offers and rejections, and set a day to follow up.

</td>
<td width="50%">
  <picture><source srcset="assets/readme-features/proof.webp" type="image/webp"><img src="assets/readme-features/proof.poster.jpg" alt="A sent application: the pointer opens the Proof sheet with its confirmation number, flips it over to the captured confirmation page and back, then returns to the log" width="100%" /></picture>
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### Chat with your agent

Open a chat with Claude Code, Codex, Gemini CLI or OpenCode in a folder on your PC, or continue it in a terminal. You choose how much an agent may do there without asking, and a request that needs your permission waits for you.

</td>
<td width="50%">
  <picture><source srcset="assets/readme-features/chat.webp" type="image/webp"><img src="assets/readme-features/chat.poster.jpg" alt="The Chat view: a card in which Claude Code asks to run a command; the pointer presses Allow, the command runs, and the agent's reply streams in" width="100%" /></picture>
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### You decide when AI is used

Most of the work is done by ordinary code, to keep token use low. For each small task an agent can help with, such as reading a résumé the rules cannot or placing an unusual form field, you choose whether it asks first, runs by itself or never runs, and you see the calls and tokens used today.

</td>
<td width="50%">
  <picture><source srcset="assets/readme-features/ai-use.webp" type="image/webp"><img src="assets/readme-features/ai-use.poster.jpg" alt="Settings, AI use: the pointer sets one task to Ask, one to Never and one to Automatic, each change is saved, then sets all three back to Follow" width="100%" /></picture>
</td>
</tr>
</table>

**Also in the box:**

- **Bring your work in**: import résumés (PDF or DOCX), a LinkedIn export, a spreadsheet of past applications or a folder of notes, and connect code projects from a folder or GitHub. You review what was found before anything is added.
- **Take over the tab**: when a form needs a sign-in, a CAPTCHA or a step only you can finish, you take control of the application's browser tab and hand it back when you are done.
- **Company sites**: on employer portals that need an account, you sign in yourself, and what a site may do by itself can be switched on only after one run you watched.
- **Application portals**: instructions for Greenhouse, Lever, Ashby, Workday, iCIMS, SmartRecruiters, Workable, Avature and Oracle Recruiting, and a careful generic mode for other sites. Each one says how far it has been tested: see [`desktop/skill/portals`](desktop/skill/portals).
- **Cover letters**: assembled from paragraphs you have approved, when a form asks for one.
- **Pacing**: limits on how many applications go out per day and per employer.
- **Web view (optional)**: off by default. Turn it on and sign in on the [Nostavio website](https://nostavio.com) to check your applications from a browser. Your PC then reports the company, the role and the stage of each application, never your answers or your résumé. The app works fully without it.
- **A second PC**: pair another PC over Tailscale and follow your applications from its window.
- **Terminals**: PowerShell sessions on your PC, inside the window.

---

## Supported agents

Nostavio has no AI model of its own and never sees an API key. It uses an agent command-line tool you already have installed and signed in to.

<p>
  <a href="https://claude.com/claude-code"><kbd>Claude Code</kbd></a> &nbsp;
  <a href="https://github.com/openai/codex"><kbd>Codex</kbd></a> &nbsp;
  <a href="https://github.com/google-gemini/gemini-cli"><kbd>Gemini CLI</kbd></a> &nbsp;
  <a href="https://opencode.ai"><kbd>OpenCode</kbd></a>
</p>

Settings shows which agents were found on your PC and what each one is ready for.

---

## Install

**[Download Nostavio for Windows](https://nostavio.com/download)** and run the installer (`Nostavio_<version>_x64-setup.exe`). Nostavio itself installs for the current user and needs no administrator rights. Every version is also on the [releases page](https://github.com/kevincui1034/nostavio/releases).

Setup brings what the app needs to run:

- **WebView2 runtime**: installed by setup when it is missing (it is already on most Windows 10 and 11 PCs).
- **Google Chrome**: Nostavio fills in forms in Chrome. If Chrome is not on the PC, setup asks whether to install it and, if you say yes, downloads it straight from Google. Google's installer may show a Windows permission prompt.
- **An AI agent**: this is your own account, so setup cannot do it for you. On first run, **Install Claude Code** runs Anthropic's official installer inside the app and then takes you to sign in. Claude Code needs a paid Claude plan or a Console account. Codex and the other agents are found automatically if you already have them.

After that, the first run asks for your résumé or past work and the roles you want.

- **Windows SmartScreen**: the installer is not code-signed yet, so Windows warns about an unknown publisher (More info › Run anyway). If you would rather not trust a download, [build it yourself](CONTRIBUTING.md#build-from-source).
- **Updates**: when a new version is released, the app offers it the next time it opens. Updates are signed, and the app refuses one that is not signed with the release key.
- **Your data stays on your PC**: résumés, answers, applications and notes live in a local folder (`%LOCALAPPDATA%\Nostavio`). There is no Nostavio account to create to use the app.

---

## Community & support

- **Bugs and ideas**: open an [issue](https://github.com/kevincui1034/nostavio/issues).
- **Security**: please do not report security problems in a public issue. See [SECURITY.md](SECURITY.md).
- **Website**: [nostavio.com](https://nostavio.com), with a [demo that runs in your browser](https://nostavio.com/demo) on fictional data.

---

## Developing

Want to build Nostavio yourself or send a change? See [CONTRIBUTING.md](CONTRIBUTING.md). Everything the app is made of is under [`desktop/`](desktop/).

## Licence

Copyright © 2026 the Nostavio authors.

Nostavio is free software: you can redistribute it and/or modify it under the terms of the
[GNU Affero General Public License, version 3](LICENSE) as published by the Free Software
Foundation. It is distributed in the hope that it will be useful, but **without any warranty**;
see the licence for details.

Third-party material keeps its own licence: the résumé template in `desktop/templates` is based on
Jake Gutierrez's résumé template (MIT), and the bundled fonts carry their licence files beside them
(SIL Open Font License, GUST Font License).
