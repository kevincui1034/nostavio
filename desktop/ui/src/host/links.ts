// Links that leave the window (a posting, an install page, release notes). The shell opens them
// in the user's browser; when it cannot (no default browser, a policy, an address the shell
// refuses), the press used to do nothing. Now the address is copied and the window says so.

import { copyText } from "../terminals/clipboard";
import { openUrl } from "./actions";
import { notice } from "./notice";

/** What the window says when a link could not be opened. */
export function linkFailureWords(url: string, copied: boolean): string {
  return copied ? "That link could not be opened. Its address was copied: paste it into your browser." : `That link could not be opened. Its address is ${url}`;
}

/** Open `url` in the browser; on failure copy it and say so. Never rejects. */
export async function openLink(url: string): Promise<void> {
  try {
    await openUrl(url);
  } catch {
    let copied = false;
    try {
      copied = await copyText(url);
    } catch {
      copied = false;
    }
    notice(linkFailureWords(url, copied));
  }
}
