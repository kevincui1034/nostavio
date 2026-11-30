// A demo session's scrollback for the browser mock (`?demo&terms=rich#/terminals`): colour,
// a table, wide characters and a prompt waiting at the cursor. Fictional.

const E = "\x1b[";
const reset = `${E}0m`;
const prompt = `PS ${E}34mC:\\Users\\demo\\code\\ledgerline${reset}> `;

function swatches(): string {
  let row1 = "";
  let row2 = "";
  for (let i = 0; i < 8; i++) row1 += `${E}4${i}m    ${reset}`;
  for (let i = 0; i < 8; i++) row2 += `${E}10${i}m    ${reset}`;
  let dots1 = "";
  let dots2 = "";
  for (let i = 0; i < 8; i++) dots1 += `${E}3${i}m● ${reset}`;
  for (let i = 0; i < 8; i++) dots2 += `${E}9${i}m● ${reset}`;
  let ramp = "";
  for (let i = 232; i < 256; i++) ramp += `${E}48;5;${i}m  ${reset}`;
  let grad = "";
  for (let i = 0; i < 24; i++) {
    const t = i / 23;
    const r = Math.round(52 + (220 - 52) * t);
    const g = Math.round(91 + (140 - 91) * t);
    const b = Math.round(243 + (150 - 243) * t);
    grad += `${E}48;2;${r};${g};${b}m  ${reset}`;
  }
  return [
    `${row1}   ${dots1}`,
    `${row2}   ${dots2}`,
    ramp,
    `${grad}  ${E}1mbold${reset} ${E}4munderline${reset} ${E}7minverse${reset} ${E}2mdim${reset} ${E}3mitalic${reset}`,
  ].join("\r\n");
}

export const RICH_SCROLLBACK = [
  `${E}2mPowerShell 7.6.0${reset}`,
  "",
  `${prompt}git status --short`,
  ` ${E}31mM${reset} src/ledger.go`,
  ` ${E}31mM${reset} src/ledger_test.go`,
  `${E}32mA${reset}  docs/設計メモ.md`,
  `${E}31m??${reset} notes/next.md`,
  `${prompt}Get-ChildItem src | Format-Table Name, Length, LastWriteTime`,
  "",
  `${E}32;1mName           ${E}0m ${E}32;1mLength${E}0m ${E}32;1mLastWriteTime${reset}`,
  `${E}32;1m----           ${E}0m ${E}32;1m------${E}0m ${E}32;1m-------------${reset}`,
  "ledger.go       14 812 11/20/2026 09:41",
  "ledger_test.go   9 377 11/20/2026 09:44",
  "parse.go         6 105 11/18/2026 16:02",
  "report.go        3 990 11/12/2026 10:15",
  "",
  `${prompt}go test ./...`,
  `${E}32mok${reset}  \tledgerline/src\t0.412s`,
  `${E}32mok${reset}  \tledgerline/report\t0.108s`,
  `${E}33m?${reset}   \tledgerline/cmd\t[no test files]`,
  `${prompt}.\\colors.ps1`,
  swatches(),
  prompt,
].join("\r\n");
