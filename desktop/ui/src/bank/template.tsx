// Bank › Template: `Jake` with a drawn thumbnail of the layout and `ACTIVE`; `Your own layout`
// with `Choose file` → `rebuildTemplate` (`REBUILDING 40s`) → the rebuilt page beside a card for
// the original (`Open original`, `Open preview`), `Full-line bullets`, the ink pill `Approve`
// and `Discard`. Once approved, either layout can be chosen as active. The preview waiting for a
// decision lives in a small module store, so leaving the Bank does not lose it.

import { useState, useSyncExternalStore } from "react";
import { LONG, approveTemplate, openPath, pickFile, rebuildTemplate, saveSettings } from "../host/actions";
import type { Settings, TemplatePreview } from "../host/gen";
import { useAutomationAgent } from "../host/actions-rules";
import { useLong } from "../host/store";
import { asHostError } from "../host/transport";
import { InkPill, LongCall, Tag, ThatPcOnly } from "../theme/parts";
import { Failure, Mono, OutlineButton, SheetHead, TextButton } from "./parts";
import styles from "./template.module.css";
import { prefersReducedMotion } from "../theme/motion";
import { gateAt } from "../settings/ai-use.logic";

/* ------------------------------------------------------------------ */
/* The preview waiting for a decision, and the approved layout's id    */
/* ------------------------------------------------------------------ */

const KEY = "nostavio.ownTemplate";
type Own = { id: string; png: string } | null;
type TemplateState = { preview: TemplatePreview | null; own: Own };

function readOwn(): Own {
  try {
    const raw = window.localStorage.getItem(KEY);
    const v = raw ? (JSON.parse(raw) as Own) : null;
    return v && typeof v.id === "string" ? v : null;
  } catch {
    return null;
  }
}

let tpl: TemplateState = { preview: null, own: typeof window === "undefined" ? null : readOwn() };
const listeners = new Set<() => void>();
const setTpl = (patch: Partial<TemplateState>) => {
  tpl = { ...tpl, ...patch };
  listeners.forEach((fn) => fn());
};
const subscribe = (fn: () => void) => {
  listeners.add(fn);
  return () => {
    listeners.delete(fn);
  };
};
const useTpl = () => useSyncExternalStore(subscribe, () => tpl, () => tpl);

function rememberOwn(own: Own) {
  setTpl({ own });
  try {
    if (own) window.localStorage.setItem(KEY, JSON.stringify(own));
    else window.localStorage.removeItem(KEY);
  } catch {
    // Storage may be off: the choice still holds for this session.
  }
}

const png = (b64: string) => (b64 ? `data:image/png;base64,${b64}` : "");

/* ------------------------------------------------------------------ */
/* Sheet                                                              */
/* ------------------------------------------------------------------ */

export function TemplateSheet({ settings, versions, remote }: { settings: Settings | null; versions: number; remote: boolean }) {
  const agent = useAutomationAgent("templateRebuild");
  const { preview, own } = useTpl();
  const rebuild = useLong(LONG.template);
  const [error, setError] = useState<string | null>(null);
  const [fullLine, setFullLine] = useState(false);
  const [busy, setBusy] = useState(false);
  const active = settings?.template ?? "jake";
  const ownId = own?.id ?? (active !== "jake" ? active : null);
  const rebuilding = rebuild.seconds !== null;
  // Round 5: the host's gate at this call (AI USE `templateRebuild`); `Ask` asks here first and
  // sends the yes (`confirm`), as the import screen does.
  const gate = settings ? gateAt("templateRebuild", settings.aiUse.templateRebuild, settings.answers) : "run";
  /** The file picked, waiting for the person's yes. */
  const [asking, setAsking] = useState<string | null>(null);

  const run = async (path: string, confirm: boolean) => {
    setAsking(null);
    const p = await rebuildTemplate(path, confirm);
    if (p) setTpl({ preview: p });
  };
  const choose = async () => {
    setError(null);
    const path = await pickFile("template");
    if (!path) return;
    if (gate === "ask") setAsking(path);
    else await run(path, false);
  };
  const use = async (id: string) => {
    if (!settings || id === active) return;
    setError(null);
    try {
      await saveSettings({ ...settings, template: id });
    } catch (e) {
      setError(asHostError(e).message);
    }
  };
  const approve = async () => {
    if (!preview) return;
    setBusy(true);
    setError(null);
    try {
      await approveTemplate(preview.templateId, fullLine);
      rememberOwn({ id: preview.templateId, png: preview.rebuiltPng });
      setTpl({ preview: null });
    } catch (e) {
      setError(asHostError(e).message);
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className={styles.sheet}>
      <SheetHead label="TEMPLATE" />

      <div className={styles.cards}>
        <article className={styles.card} data-active={active === "jake" || undefined}>
          <JakeThumb />
          <div className={styles.cardText}>
            <div className={styles.cardHead}>
              <h4 className={styles.title}>Jake</h4>
              {active === "jake" ? <Tag tone="ink">ACTIVE</Tag> : <OutlineButton onClick={() => void use("jake")}>Use</OutlineButton>}
            </div>
            <p className={styles.line}>One page, letter size.</p>
            <Mono tone="muted">{versions} VERSIONS</Mono>
          </div>
        </article>

        <article className={styles.card} data-active={(ownId !== null && active === ownId) || undefined}>
          {own?.png ? (
            <img className={styles.thumb} src={png(own.png)} alt="" />
          ) : (
            <span className={styles.blank} aria-hidden="true">
              <span>+</span>
            </span>
          )}
          <div className={styles.cardText}>
            <div className={styles.cardHead}>
              <h4 className={styles.title}>Your own layout</h4>
              {ownId && active === ownId && <Tag tone="ink">ACTIVE</Tag>}
              {ownId && active !== ownId && <OutlineButton onClick={() => void use(ownId)}>Use</OutlineButton>}
            </div>
            <p className={styles.line}>Keeps your format.</p>
            {rebuilding ? (
              <LongCall word="REBUILDING" seconds={rebuild.seconds} />
            ) : asking ? (
              <span className={styles.choose} role="group" aria-label={`Rebuild with ${agent}?`}>
                <span className={styles.line}>Rebuild this template with {agent}? It reads the file once.</span>
                <OutlineButton onClick={() => void run(asking, true)}>Rebuild</OutlineButton>
                <TextButton onClick={() => setAsking(null)}>Not now</TextButton>
              </span>
            ) : (
              <span className={styles.choose}>
                <OutlineButton disabled={remote} onClick={() => void choose()}>
                  Choose file
                </OutlineButton>
                {remote && <ThatPcOnly />}
              </span>
            )}
          </div>
        </article>
      </div>

      {rebuild.failed && !rebuilding && <Failure className={styles.fail}>{rebuild.failed}</Failure>}
      {error && <Failure className={styles.fail}>{error}</Failure>}

      {preview && (
        <section
          className={styles.preview}
          aria-label="Rebuilt layout"
          ref={(el) => {
            // The preview lands below the cards: bring it into the sheet's view once.
            if (el && !el.dataset.shown) {
              el.dataset.shown = "1";
              el.scrollIntoView({ block: "nearest", behavior: prefersReducedMotion() ? "auto" : "smooth" });
            }
          }}
        >
          <header className={styles.previewHead}>
            <Mono tone="ink">PREVIEW</Mono>
            <Mono tone="muted">SIDE BY SIDE</Mono>
          </header>
          <div className={styles.pages}>
            <figure className={styles.page}>
              <figcaption>
                <Mono>REBUILT</Mono>
              </figcaption>
              {preview.rebuiltPng ? <img src={png(preview.rebuiltPng)} alt="The rebuilt layout, first page" /> : <span className={styles.noImage}>NO IMAGE</span>}
            </figure>
            <figure className={styles.page}>
              <figcaption>
                <Mono>ORIGINAL</Mono>
              </figcaption>
              {preview.originalPng ? <img src={png(preview.originalPng)} alt="Your original, first page" /> : <span className={styles.noImage}>NO IMAGE</span>}
              <span className={styles.opens}>
                <OutlineButton icon="arrowUpRight" disabled={remote || !preview.originalPath} onClick={() => preview.originalPath && void openPath(preview.originalPath)}>
                  Open original
                </OutlineButton>
                <OutlineButton icon="arrowUpRight" disabled={remote || !preview.previewPath} onClick={() => preview.previewPath && void openPath(preview.previewPath)}>
                  Open preview
                </OutlineButton>
              </span>
            </figure>
          </div>
          <div className={styles.decide}>
            <button type="button" role="switch" aria-checked={fullLine} className={styles.switch} onClick={() => setFullLine((v) => !v)}>
              <span className={styles.track} aria-hidden="true">
                <span className={styles.knob} />
              </span>
              <span>Full-line bullets</span>
            </button>
            <span className={styles.decideActions}>
              <TextButton onClick={() => setTpl({ preview: null })}>Discard</TextButton>
              <InkPill icon="check" disabled={busy} onClick={() => void approve()}>
                Approve
              </InkPill>
            </span>
          </div>
        </section>
      )}
    </div>
  );
}

/** Jake's layout, drawn: centred name and contact, ruled sections, entries and bullet lines. */
function JakeThumb() {
  const rows: { y: number; kind: "rule" | "head" | "bullet" }[] = [];
  let y = 30;
  for (let s = 0; s < 4; s++) {
    rows.push({ y, kind: "rule" });
    y += 7;
    for (let e = 0; e < (s === 0 ? 1 : 2); e++) {
      rows.push({ y, kind: "head" });
      y += 7;
      for (let b = 0; b < (s === 0 ? 1 : 2); b++) {
        rows.push({ y, kind: "bullet" });
        y += 5.5;
      }
      y += 2;
    }
    y += 2;
  }
  return (
    <svg className={styles.thumb} viewBox="0 0 96 124" aria-hidden="true" focusable="false">
      <rect x="0.5" y="0.5" width="95" height="123" rx="2" className={styles.thumbPaper} />
      <rect x="30" y="10" width="36" height="4" rx="1" className={styles.thumbInk} />
      <rect x="20" y="18" width="56" height="2" rx="1" className={styles.thumbSoft} />
      {rows.map((r, i) =>
        r.kind === "rule" ? (
          <g key={i}>
            <rect x="9" y={r.y - 3} width="22" height="2.4" rx="0.8" className={styles.thumbInk} />
            <path d={`M9 ${r.y}H87`} className={styles.thumbRule} />
          </g>
        ) : r.kind === "head" ? (
          <g key={i}>
            <rect x="9" y={r.y} width="30" height="2.4" rx="0.8" className={styles.thumbInk} />
            <rect x="70" y={r.y} width="17" height="2" rx="0.8" className={styles.thumbSoft} />
          </g>
        ) : (
          <g key={i}>
            <circle cx="12" cy={r.y + 1} r="0.8" className={styles.thumbSoftFill} />
            <rect x="15" y={r.y} width={i % 3 === 0 ? 64 : 70} height="1.8" rx="0.8" className={styles.thumbSoft} />
          </g>
        ),
      )}
    </svg>
  );
}
