// Settings › Web view (plans/nostavio-web-view-link.md §4): the switch, off by default. Turning
// it on asks the host for a code (`website.link_start`), shown large with `Open the website`
// (the page the host checked is on the website's own address) and the time left; once the user
// has signed in on the website the PC is connected by itself. Turning it off asks once, then
// disconnects (`website.unlink`). The GitHub look-up's switch is Basic; the website's address
// and the old hand-made connection (status address and token) are Advanced. On another PC the
// switch is `ON THAT PC ONLY`. While no address is known the page asks for it inline. The code
// and the page to open come only from `website.link_start` / `website.link_view` (the host gives
// them to the window on the host PC alone): another PC sees that linking is in progress, and the
// website's address and the status address read `ON THAT PC ONLY` there. Security round (H7): a
// GitHub name the website account shows later is never looked up by itself; one quiet line asks
// (`Look up`, `Not now`), answered from the host PC's window only.

import { useEffect, useState, type FormEvent } from "react";
import { answerGithubOffer, cancelWebView, linkWebView, loadWebViewLink, setWebsiteToken, unlinkWebView } from "../host/actions";
import { openLink } from "../host/links";
import { useWebViewLink } from "../host/store";
import { useNow } from "../host/time";
import { asHostError } from "../host/transport";
import { useConfirmOnce } from "../theme/confirm";
import { Icon, InkPill, ThatPcOnly, cx } from "../theme/parts";
import { StateWord, TextField, Toggle } from "./controls";
import { Row, Section } from "./frame";
import { Advanced } from "./level";
import type { Kit } from "./sections";
import { connectedWords, countdown, githubOfferOf, githubOfferWords, lastSentWords, offAsksFirst, privacyUrl, siteOrigin, statusPageUrl, switchOn, viewOf, type WebViewView } from "./web-view.logic";
import settings from "./settings.module.css";
import styles from "./web-view.module.css";

const OFF_WORDS = "Stops sending and disconnects this PC on the website. What was already sent stays there until you delete it on the website.";

export function WebViewSection({ s, st, remote, marks, run, save }: Kit) {
  const site = s.siteUrl ?? "";
  const origin = siteOrigin(site);
  const link = useWebViewLink();
  const view: WebViewView = st ? viewOf(st.webView, site, remote ? null : link) : { kind: "off", problem: null };
  const linking = view.kind === "linking";
  // The code again after leaving Settings or a reload: asked of the host (the window on the host
  // PC only; another PC never gets it).
  useEffect(() => {
    if (linking && !remote && link === null) void loadWebViewLink().catch(() => {});
  }, [linking, remote, link]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const confirm = useConfirmOnce<"off">();
  /** Linked through the website: the status address is Web view's (the host keeps it so). */
  const linked = (view.kind === "on" || view.kind === "failing") && view.account !== null;
  /** H7: a GitHub name the website's re-check showed, never looked up until the user says so. */
  const offer = githubOfferOf(st?.webView);

  const act = (work: () => Promise<unknown>) => {
    setBusy(true);
    setError(null);
    work()
      .catch((e: unknown) => setError(asHostError(e).message))
      .finally(() => setBusy(false));
  };
  const flip = (on: boolean) => {
    if (on) return act(linkWebView);
    if (offAsksFirst(view)) return confirm.ask("off");
    act(cancelWebView);
  };
  const turnOff = () => {
    confirm.cancel();
    act(unlinkWebView);
  };

  return (
    <Section id="webView" title="WEB VIEW" mark={marks.webView}>
      <Row
        name="Web view"
        row="web-view"
        note={
          <div className={styles.body}>
            <p className={styles.line}>
              Shows where your applications stand on your status page on the Nostavio website: the company, the role, the stage. Never your answers or your résumé.
              {origin && (
                <>
                  {" "}
                  <button type="button" className={styles.link} onClick={() => void openLink(privacyUrl(origin))}>
                    What is sent
                  </button>
                </>
              )}
            </p>
            {view.kind === "noAddress" && (
              <div className={styles.ask}>
                <span className={styles.askWord}>Give the website&apos;s address to turn Web view on.</span>
                <TextField label="Website address" type="url" value={site} placeholder="https://" width="16rem" disabled={remote} onCommit={(v) => save("webView", { ...s, siteUrl: v })} />
                {remote && <ThatPcOnly />}
              </div>
            )}
            {view.kind === "off" && view.problem && <p className={styles.problem}>{view.problem}</p>}
            {view.kind === "linking" && <Linking view={view} remote={remote} busy={busy} onCancel={() => act(cancelWebView)} />}
            {view.kind === "on" && <Connected account={view.account} lastSentAt={view.lastSentAt} origin={origin} />}
            {view.kind === "failing" && view.connected && (
              <>
                <Connected account={view.account} lastSentAt={view.lastSentAt} origin={origin} failing />
                <p className={styles.problem}>{view.problem}</p>
              </>
            )}
            {view.kind === "failing" && !view.connected && (
              <div className={styles.retry}>
                <p className={styles.problem}>{view.problem}</p>
                {!remote && (
                  <button type="button" className={settings.small} disabled={busy} onClick={() => act(linkWebView)}>
                    Try again
                  </button>
                )}
              </div>
            )}
            {offer && <GithubOffer name={offer} remote={remote} busy={busy} onAnswer={(lookUp) => act(() => answerGithubOffer(lookUp))} />}
            {confirm.asking === "off" && (
              <p className={styles.confirm} aria-label="Turn Web view off?" {...confirm.group}>
                <span className={styles.askWord}>{OFF_WORDS}</span>
                <button type="button" className={styles.ink} aria-disabled={busy || undefined} onClick={turnOff}>
                  Turn off
                </button>
                <button type="button" className={styles.link} {...confirm.safe("off")} onClick={confirm.cancel}>
                  Keep it on
                </button>
              </p>
            )}
            {error && (
              <p className={settings.fail} role="alert">
                {error}
              </p>
            )}
          </div>
        }
      >
        <span className={settings.pair}>
          {remote ? (
            <>
              <Toggle label="Web view" on={switchOn(view)} disabled onChange={() => {}} />
              <ThatPcOnly />
            </>
          ) : (
            <Toggle label="Web view" on={switchOn(view)} disabled={busy || view.kind === "noAddress"} onChange={flip} extra={confirm.trigger("off")} />
          )}
        </span>
      </Row>
      <Row row="github-on-connect" name="Look up my GitHub projects when I connect" wrap note={<p className={styles.quiet}>When you sign in on the website with GitHub, this PC looks up your public projects once and puts them in the import review. Nothing is added until you confirm.</p>}>
        <Toggle label="Look up my GitHub projects when I connect" on={s.githubOnConnect ?? true} onChange={(v) => save("webView", { ...s, githubOnConnect: v })} />
      </Row>
      <Advanced rows={["site-address", "address", "token"]} changed={[...(site ? ["site-address"] : []), ...(s.statusUploadUrl ? ["address"] : [])]}>
        <Row row="site-address" name="Website address">
          <span className={settings.pair}>
            <TextField label="Website address" type="url" value={site} placeholder="https://" width="16rem" disabled={remote} onCommit={(v) => save("webView", { ...s, siteUrl: v })} />
            {remote && <ThatPcOnly />}
          </span>
        </Row>
        <p className={styles.byHand}>
          <span className={styles.byHandWord}>CONNECT BY HAND</span>
          <span className={styles.quiet}>An address and a token from the website, if you made a connection code there.</span>
        </p>
        <Row row="address" name="Status address" note={linked ? <p className={styles.quiet}>Set by Web view. Turn Web view off to change it.</p> : undefined}>
          <span className={settings.pair}>
            <TextField label="Status address" type="url" value={s.statusUploadUrl ?? ""} placeholder="https://" width="16rem" disabled={linked || remote} onCommit={(v) => save("webView", { ...s, statusUploadUrl: v || null })} />
            {remote && <ThatPcOnly />}
          </span>
        </Row>
        <Row row="token" name="Token">
          {remote ? (
            <span className={settings.pair}>
              <input className={settings.token} type="password" disabled aria-label="Website token" placeholder="Paste token" />
              <ThatPcOnly />
            </span>
          ) : (
            <TokenForm onSend={(token) => run("webView", () => setWebsiteToken(token))} />
          )}
        </Row>
      </Advanced>
    </Section>
  );
}

/** Linking: the code, large; `Open the website`; the time left; `Cancel`. */
function Linking({ view, remote, busy, onCancel }: { view: Extract<WebViewView, { kind: "linking" }>; remote: boolean; busy: boolean; onCancel: () => void }) {
  const now = useNow(1000, true);
  const code = view.code;
  return (
    <div className={styles.linking}>
      {code ? (
        <>
          <div className={styles.codeLine}>
            <span className={styles.code} aria-label={`Code ${code.split("").join(" ")}`}>
              {code}
            </span>
            <CopyCode value={code} />
          </div>
          <p className={styles.quiet}>Check that the website shows this code, then press Connect there.</p>
        </>
      ) : remote ? (
        <p className={styles.thatPcLine}>
          <span className={styles.quiet}>The code is shown on that PC.</span>
          <ThatPcOnly />
        </p>
      ) : null}
      <div className={styles.actions}>
        {!remote && view.verifyUrl && (
          <InkPill icon="arrowUpRight" onClick={() => view.verifyUrl && void openLink(view.verifyUrl)}>
            Open the website
          </InkPill>
        )}
        <span className={styles.mono} role="status">
          WAITING FOR YOU TO SIGN IN · {countdown(view.expiresAt, now)}
        </span>
        {!remote && (
          <button type="button" className={styles.link} disabled={busy} onClick={onCancel}>
            Cancel
          </button>
        )}
      </div>
      {view.problem && <p className={styles.problem}>{view.problem}</p>}
    </div>
  );
}

/**
 * H7: the one quiet line for a GitHub name the website account shows now. `Look up` and `Not
 * now` answer it (`website.github_offer`); only the real window on the host PC can, so another
 * PC sees the line with `ON THAT PC ONLY` and no buttons.
 */
function GithubOffer({ name, remote, busy, onAnswer }: { name: string; remote: boolean; busy: boolean; onAnswer: (lookUp: boolean) => void }) {
  const w = githubOfferWords(name);
  return (
    <div className={styles.offer} role="group" aria-label="A GitHub name to look up">
      <p className={styles.offerLine}>
        {w.before}
        <span className={styles.offerName}>{w.name}</span>
        {w.after}
      </p>
      {remote ? (
        <ThatPcOnly />
      ) : (
        <span className={styles.offerButtons}>
          <button type="button" className={settings.small} disabled={busy} onClick={() => onAnswer(true)}>
            Look up
          </button>
          <button type="button" className={styles.link} disabled={busy} onClick={() => onAnswer(false)}>
            Not now
          </button>
        </span>
      )}
    </div>
  );
}

/** Connected: the account, when the last update went through, the status page. */
function Connected({ account, lastSentAt, origin, failing = false }: { account: string | null; lastSentAt: string | null; origin: string | null; failing?: boolean }) {
  const now = useNow(30_000, true);
  return (
    <div className={styles.connected}>
      <StateWord tone={failing ? "warn" : "ok"}>{failing ? "ON · NOT SENDING" : connectedWords(account)}</StateWord>
      <span className={styles.mono}>{lastSentWords(lastSentAt, now)}</span>
      {origin && (
        <button type="button" className={settings.small} onClick={() => void openLink(statusPageUrl(origin))}>
          Open my status page
        </button>
      )}
    </div>
  );
}

/** The code to the clipboard (`COPIED` for a moment). */
function CopyCode({ value }: { value: string }) {
  const [copied, setCopied] = useState(false);
  const copy = () => {
    const done = () => {
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1600);
    };
    try {
      if (navigator.clipboard?.writeText) {
        navigator.clipboard.writeText(value).then(done, () => {});
        return;
      }
    } catch {
      /* nothing to copy with */
    }
  };
  return (
    <button type="button" className={cx(styles.copy, copied && styles.copied)} aria-label="Copy the code" onClick={copy}>
      <Icon name={copied ? "check" : "copy"} size={15} />
      <span className={styles.copyWord}>{copied ? "COPIED" : "COPY"}</span>
    </button>
  );
}

/** Write-only: the field never shows a stored token and empties once sent. */
function TokenForm({ onSend }: { onSend: (token: string) => void }) {
  const [token, setToken] = useState("");
  const submit = (e: FormEvent) => {
    e.preventDefault();
    const t = token.trim();
    if (!t) return;
    onSend(t);
    setToken("");
  };
  return (
    <form className={settings.pair} onSubmit={submit}>
      <input
        className={settings.token}
        type="password"
        aria-label="Website token"
        placeholder="Paste token"
        autoComplete="off"
        spellCheck={false}
        value={token}
        onChange={(e) => setToken(e.target.value)}
      />
      <button type="submit" className={settings.small} disabled={!token.trim()}>
        Save
      </button>
    </form>
  );
}
