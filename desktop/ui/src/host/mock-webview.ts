// The browser demo's Web view (plans/nostavio-web-view-link.md §4): the link to the user's
// account on the Nostavio website, as the host's `website.link_start`, `website.link_cancel`,
// `website.unlink` and `import.take_found` answer, with the host's own sentences. The demo
// never contacts a site: turning Web view on shows a fictional code, and about eight seconds
// later the "website" approves it (juno@example.com, GitHub `juno-marsh`), the projects found
// on GitHub follow as `import.found` (the import review on Home). `webview=<state>` opens on
// one state and holds it (no approval comes); see `WEBVIEW_FLAGS`. As on the host, the code and
// the page are never in the status: `website.link_start` and `website.link_view` give them, and
// both refuse another PC (`state=remote`), which sees only that linking is in progress.
// Security round (H7): `githuboffer=<name>` connects the PC and has the website's re-check show
// another GitHub name; `website.github_offer` answers it (host PC only), and a look-up's batch
// carries `from` (where the name came from), as the host's.

import type { DemoFixture, FoundImport, PendingLink, WebViewStatus } from "./gen";
import { githubBatch } from "./mock-import";
import type { MockCtx, MockHandlers } from "./mock-types";
import { clone } from "./mock-types";
import { toIso } from "./time";
import { HostError } from "./transport";

export const WEBVIEW_FLAGS: Record<string, string> = {
  webview:
    "off (the default: Web view off, the website's address known) · linking (the code KTQX-4MRN shown, waiting for the sign-in, no approval comes) · on (connected as juno@example.com, last sent 4 min ago) · failing (connected, the website does not take the updates) · expired (off: the code expired) · denied (off: Not mine was pressed on the website) · noaddress (off, no website address yet: the page asks for it)",
  githuboffer:
    "a GitHub name (letters, digits, hyphens; also read as githubOffer): connected (as webview=on unless webview=failing), and the website's re-check shows that name: Settings › Web view asks `Your account now shows the GitHub name <name>. Look up its projects?` (`Look up` raises the import review with where the name came from; `Not now` clears it)",
};

/** The demo's website (fictional). */
export const DEMO_SITE = "https://nostavio.example";
export const DEMO_CODE = "KTQX-4MRN";
export const DEMO_ACCOUNT = "juno@example.com";

/** The host's sentences (nv-host `services/web_view.rs`). */
export const WEBVIEW_WORDS = {
  noAddress: "Give the website's address first.",
  alreadyOn: "Web view is already on.",
  denied: "The code was marked Not mine on the website, so this PC was not connected.",
  expired: "The code expired before this PC was connected. Turn Web view on again for a new code.",
  notSending: "The website did not take the latest update. Nostavio will keep trying.",
  thatPc: "website.link_start is only available on the host PC",
  siteHostOnly: "Where status is sent is set on that PC only: the website's address and the status address.",
  /** Where a looked-up GitHub name came from (nv-host `FROM_FIRST_APPROVAL`, `FROM_LATER_CHECK`). */
  fromFirstApproval: "The GitHub name your website account gave when this PC was connected.",
  fromLaterCheck: "A GitHub name your website account showed later. You chose to look it up in Settings.",
  noOffer: "There is no GitHub name waiting for an answer.",
} as const;

/** A GitHub user name as the host accepts one (nv-host `github_login_ok`). */
export const githubLoginOk = (name: string): boolean => name.length <= 39 && /^[A-Za-z0-9](?:[A-Za-z0-9-]*[A-Za-z0-9])?$/.test(name) && !name.includes("--");

/** The `githuboffer=<name>` flag (also read as `githubOffer`), when it is a GitHub name. */
function offerFlag(flag: (name: string) => string | undefined): string | null {
  const name = (flag("githuboffer") ?? flag("githubOffer") ?? "").trim();
  return name && githubLoginOk(name) ? name : null;
}

/** The demo's pending link (the code is never in the status). */
let demoLink: PendingLink | null = null;

/** `settings.set` from another PC: refused when it changes where status is sent (as the host). */
export function refuseSiteChange(before: { siteUrl?: string; statusUploadUrl: string | null }, next: { siteUrl?: string; statusUploadUrl: string | null }): void {
  const same = (next.siteUrl ?? "").trim() === (before.siteUrl ?? "").trim() && (next.statusUploadUrl ?? "").trim() === (before.statusUploadUrl ?? "").trim();
  if (!same) throw new HostError("forbidden", WEBVIEW_WORDS.siteHostOnly);
}

const OFF: WebViewStatus = {
  state: "off",
  expiresAt: null,
  account: null,
  pcName: null,
  lastSentAt: null,
  problem: null,
  githubOffer: null,
};

/** The demo opens on the state `webview=` names. `start`: the demo clock's now (ms). */
export function applyWebViewFlags(db: DemoFixture, flag: (name: string) => string | undefined, start: number): void {
  const which = flag("webview");
  db.settings.siteUrl = which === "noaddress" ? "" : DEMO_SITE;
  const linked = { account: DEMO_ACCOUNT, pcName: db.status.hostName };
  switch (which) {
    case "linking":
      // `WAITING FOR YOU TO SIGN IN · 9:41` a few seconds after the page loads.
      demoLink = { userCode: DEMO_CODE, verifyUrl: `${DEMO_SITE}/app/connect?code=${DEMO_CODE}`, expiresAt: toIso(start + 585_900) };
      db.status.webView = { ...OFF, state: "linking", expiresAt: demoLink.expiresAt };
      break;
    case "on":
      db.settings.statusUploadUrl = `${DEMO_SITE}/api/status`;
      db.status.statusUpload = "ready";
      db.status.webView = { ...OFF, state: "on", ...linked, lastSentAt: toIso(start - 4 * 60_000) };
      break;
    case "failing":
      db.settings.statusUploadUrl = `${DEMO_SITE}/api/status`;
      db.status.statusUpload = "failing";
      db.status.webView = { ...OFF, state: "failing", ...linked, lastSentAt: toIso(start - 3 * 3_600_000), problem: WEBVIEW_WORDS.notSending };
      break;
    case "expired":
      db.status.webView = { ...OFF, problem: WEBVIEW_WORDS.expired };
      break;
    case "denied":
      db.status.webView = { ...OFF, problem: WEBVIEW_WORDS.denied };
      break;
    default:
      db.status.webView = { ...OFF };
  }
  // A GitHub name the website's re-check showed (H7): only while the PC is connected.
  const offer = offerFlag(flag);
  if (offer) {
    if (db.status.webView.state !== "failing") {
      db.settings.statusUploadUrl = `${DEMO_SITE}/api/status`;
      db.status.statusUpload = "ready";
      db.status.webView = { ...OFF, state: "on", ...linked, lastSentAt: toIso(start - 4 * 60_000) };
    }
    db.status.webView = { ...db.status.webView, githubOffer: offer };
  }
}

type Methods = "website.link_start" | "website.link_view" | "website.link_cancel" | "website.unlink" | "import.take_found" | "website.github_offer";

export function handlers(ctx: MockCtx): MockHandlers<Methods> {
  let found: FoundImport[] = [];
  let approval: number | undefined;
  /** `webview=<state>` holds its state: no approval arrives by itself. */
  const frozen = ctx.flag("webview") !== undefined;
  const set = (w: WebViewStatus) => {
    if (w.state !== "linking") demoLink = null;
    ctx.db.status.webView = w;
    ctx.emit({ type: "sys.updated", data: ctx.status() });
    return clone(w);
  };
  const hostPcOnly = (method: Methods) => {
    if (ctx.host().kind === "remote") throw new HostError("forbidden", WEBVIEW_WORDS.thatPc.replace("website.link_start", method));
  };
  /** The host's look-up of a GitHub user: its public projects, found by the rules on this PC. */
  const lookUp = (user: string, from: string) => {
    window.setTimeout(() => {
      found = [{ user, title: `Projects found on GitHub for ${user}`, batch: githubBatch(user, false), at: ctx.nowIso(), from }];
      ctx.emit({ type: "import.found", data: { user } });
    }, 1500);
  };
  const approve = () => {
    ctx.db.settings.statusUploadUrl = `${DEMO_SITE}/api/status`;
    ctx.db.status.statusUpload = "ready";
    set({ ...OFF, state: "on", account: DEMO_ACCOUNT, pcName: ctx.db.status.hostName });
    // The account signed in with GitHub (the link's first approval gave the name).
    lookUp("juno-marsh", WEBVIEW_WORDS.fromFirstApproval);
  };
  return {
    "website.link_start": () => {
      hostPcOnly("website.link_start");
      const w = ctx.db.status.webView;
      if (!(ctx.db.settings.siteUrl ?? "").trim()) throw new HostError("bad_request", WEBVIEW_WORDS.noAddress);
      if (w.state === "on" || (w.state === "failing" && w.account)) throw new HostError("conflict", WEBVIEW_WORDS.alreadyOn);
      if (w.state === "linking") return { webView: clone(w), link: clone(demoLink) };
      demoLink = { userCode: DEMO_CODE, verifyUrl: `${DEMO_SITE}/app/connect?code=${DEMO_CODE}`, expiresAt: toIso(ctx.nowMs() + 600_000) };
      const next = set({ ...OFF, state: "linking", expiresAt: demoLink.expiresAt });
      window.clearTimeout(approval);
      if (!frozen) approval = window.setTimeout(approve, 8000);
      return { webView: next, link: clone(demoLink) };
    },
    "website.link_view": () => {
      hostPcOnly("website.link_view");
      return ctx.db.status.webView.state === "linking" ? clone(demoLink) : null;
    },
    "website.link_cancel": () => {
      hostPcOnly("website.link_cancel");
      window.clearTimeout(approval);
      return set({ ...OFF });
    },
    "website.unlink": () => {
      hostPcOnly("website.unlink");
      window.clearTimeout(approval);
      ctx.db.settings.statusUploadUrl = null;
      ctx.db.status.statusUpload = "off";
      return set({ ...OFF });
    },
    "import.take_found": () => {
      const out = found;
      found = [];
      return clone(out);
    },
    // H7: `Look up` or `Not now` on the GitHub name a re-check showed (the window on the host PC
    // only). The offer is cleared either way; a look-up raises the found batch with where the name
    // came from, as the host does.
    "website.github_offer": ({ lookUp: yes }) => {
      hostPcOnly("website.github_offer");
      const name = ctx.db.status.webView.githubOffer;
      if (!name || !githubLoginOk(name)) {
        set({ ...ctx.db.status.webView, githubOffer: null });
        throw new HostError("not_found", WEBVIEW_WORDS.noOffer);
      }
      const next = set({ ...ctx.db.status.webView, githubOffer: null });
      if (yes) lookUp(name, WEBVIEW_WORDS.fromLaterCheck);
      return next;
    },
  };
}
