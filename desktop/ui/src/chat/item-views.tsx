// One rendered item of a chat (round 5, area G; addendum §9): the user's message (the one bubble:
// ink, right), the agent's reply (plain text on the page, the Markdown subset, streamed or whole),
// a tool note (one mono hairline line; expands to the exact command or path and its capped
// output; a tool the agent itself refused shows the host's line under it), a permission card
// (citron, `<AGENT> ASKS`; the real command first, the agent's own description under it; only
// for an agent whose permission prompts reach Nostavio, else it reads as declined; settles to one
// line), a divider (the chat continued on another agent), and a failed turn's note. Hidden and
// bidirectional characters in a command or its description are drawn as `⟨U+202E⟩` tokens with
// `HIDDEN CHARACTERS SHOWN AS ⟨U+…⟩` (security round, H9g; hidden-chars.ts). How they group into turns (summary, reply, actions): turn-view.tsx.

import { memo, useId, useState } from "react";
import { decide } from "../host/actions-chat";
import type { ChatItem, ChatItemBody, PermissionDecision } from "../host/gen";
import { asHostError } from "../host/transport";
import { Icon, InkPill, cx } from "../theme/parts";
import { HIDDEN_NOTE, hasHidden, markHidden, showHidden } from "./hidden-chars";
import { TOOL_STATUS_WORD, decisionLine, footerLine, modeRefusal, permissionView, toolLine } from "./items";
import { Chunk, Tail } from "./markdown-view";
import { streamedFor } from "./stream";
import styles from "./item-views.module.css";

type Body<K extends ChatItemBody["kind"]> = Extract<ChatItemBody, { kind: K }>;

/* ------------------------------------------------------------------ */
/* Messages                                                           */
/* ------------------------------------------------------------------ */

export function UserMessage({ body }: { body: Body<"user"> }) {
  return (
    <div className={styles.userRow}>
      <p className={styles.user}>
        <span className="sr-only">You: </span>
        {body.text}
      </p>
    </div>
  );
}

export function AssistantMessage({ id, body }: { id: string; body: Body<"assistant"> }) {
  const s = streamedFor(id, body.text, body.done);
  const empty = body.text.trim() === "";
  return (
    <div className={styles.agentRow}>
      <div className={styles.agent} aria-busy={!body.done || undefined}>
        <span className="sr-only">Reply: </span>
        {s.chunks.map((c, i) => (
          <Chunk key={i} blocks={c} />
        ))}
        <Tail blocks={s.tail} caret={body.done ? null : <span className={styles.caret} data-empty={empty || undefined} aria-hidden="true" />} />
      </div>
    </div>
  );
}

/* ------------------------------------------------------------------ */
/* Tool card                                                          */
/* ------------------------------------------------------------------ */

export function ToolCard({ body }: { body: Body<"tool"> }) {
  const [open, setOpen] = useState(false);
  const uid = useId();
  const { verb, object } = toolLine(body);
  // Refused by the agent itself: its output is the host's line, shown under the line, not as output.
  const refusal = modeRefusal(body);
  const why = refusal?.note ?? (body.status === "denied" ? body.output.trim() : "");
  const output = refusal?.output ?? (why ? "" : body.output);
  const word = refusal ? "NOT ALLOWED" : why ? "DECLINED" : TOOL_STATUS_WORD[body.status];
  const hasDetail = body.input.trim() !== "" || output.trim() !== "";
  // H9g: a hidden character in what the row names, or in the command it ran, is drawn as a token.
  const hidden = hasHidden(object, body.input);
  return (
    <div className={styles.toolRow}>
      <div className={styles.tool} data-status={body.status} data-open={open || undefined}>
        <button
          type="button"
          className={styles.toolLine}
          aria-expanded={hasDetail ? open : undefined}
          aria-controls={hasDetail ? uid : undefined}
          aria-label={`${verb} ${showHidden(object)}, ${word.toLowerCase()}`}
          disabled={!hasDetail}
          onClick={() => setOpen((o) => !o)}
        >
          <ToolGlyph status={body.status} />
          <span className={styles.verb}>{verb}</span>
          <span className={styles.object}>
            <Marked text={object} />
          </span>
          {(body.status === "failed" || body.status === "denied") && <span className={styles.toolWord}>{word}</span>}
          {hasDetail && <Icon name="chevron" size={12} className={styles.chev} />}
        </button>
        {hidden && <p className={styles.toolHidden}>{HIDDEN_NOTE}</p>}
        {why && <p className={styles.toolWhy}>{why}</p>}
        {open && hasDetail && (
          <div id={uid} className={styles.toolDetail}>
            {body.input.trim() !== "" && (
              <p className={styles.toolInput}>
                <Marked text={body.input} />
              </p>
            )}
            {output.trim() !== "" ? (
              <pre className={styles.toolOutput} tabIndex={0} aria-label="Output">
                {output}
              </pre>
            ) : why ? null : (
              <p className={styles.toolNone}>{body.status === "running" ? "RUNNING" : "NO OUTPUT"}</p>
            )}
          </div>
        )}
      </div>
    </div>
  );
}

function ToolGlyph({ status }: { status: Body<"tool">["status"] }) {
  if (status === "running") {
    return (
      <svg className={styles.spin} width="14" height="14" viewBox="0 0 14 14" fill="none" aria-hidden="true">
        <circle cx="7" cy="7" r="5.25" stroke="currentColor" strokeOpacity="0.22" strokeWidth="1.5" />
        <path d="M7 1.75A5.25 5.25 0 0 1 12.25 7" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" />
      </svg>
    );
  }
  if (status === "done") {
    return (
      <svg className={styles.glyph} width="14" height="14" viewBox="0 0 14 14" fill="none" aria-hidden="true">
        <path d="M3.4 7.3 5.9 9.7 10.6 4.4" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" />
      </svg>
    );
  }
  if (status === "failed") {
    return (
      <svg className={styles.glyph} width="14" height="14" viewBox="0 0 14 14" fill="none" aria-hidden="true">
        <circle cx="7" cy="7" r="6" className={styles.failDisc} />
        <path d="M7 3.9v3.6M7 9.9v.05" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" />
      </svg>
    );
  }
  return (
    <svg className={styles.glyph} width="14" height="14" viewBox="0 0 14 14" fill="none" aria-hidden="true">
      <circle cx="7" cy="7" r="5.5" stroke="currentColor" strokeWidth="1.2" strokeDasharray="2 2.2" />
      <path d="M5 5l4 4M9 5 5 9" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" />
    </svg>
  );
}

/** Text with every hidden character drawn as its token (`⟨U+202E⟩`, H9g); display only. */
function Marked({ text }: { text: string }) {
  const { pieces, found } = markHidden(text);
  if (found === 0) return text;
  return pieces.map((p, i) =>
    p.kind === "text" ? (
      p.text
    ) : (
      <span key={i} className={styles.hiddenChar} title={`A hidden character, ${p.token.slice(1, -1)}`}>
        {p.token}
      </span>
    ),
  );
}

/* ------------------------------------------------------------------ */
/* Permission card                                                    */
/* ------------------------------------------------------------------ */

export function PermissionCard({
  chatId,
  item,
  offline,
  agentWord,
  cards,
}: {
  chatId: string;
  item: ChatItem & { body: Body<"permission"> };
  offline: boolean;
  /** The chat's agent in caps (`CLAUDE CODE`), for the card's head. */
  agentWord: string;
  /** The chat's agent routes its permission prompts here (`caps.permissionCards`). */
  cards: boolean;
}) {
  const b = item.body;
  const [busy, setBusy] = useState<PermissionDecision | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [shake, setShake] = useState(0);
  const view = permissionView(b, cards);

  if (view === "declined") {
    // An agent without cards never waits on Nostavio: shown as the declined tool it is.
    return (
      <ToolCard body={{ kind: "tool", tool: b.tool, verb: b.tool === "Bash" ? "ran" : "other", status: "denied", summary: b.detail || b.summary, input: b.detail, output: "", ms: null }} />
    );
  }
  if (view === "settled" && b.decision !== null) {
    return (
      <div className={styles.toolRow}>
        <p className={styles.settled} data-decision={b.decision}>
          {b.decision === "deny" ? (
            <Icon name="cross" size={12} className={styles.settledGlyph} />
          ) : (
            <Icon name="check" size={12} className={styles.settledGlyph} />
          )}
          <span className={styles.settledWords}>
            <Marked text={decisionLine(b)} />
          </span>
        </p>
      </div>
    );
  }

  const answer = (d: PermissionDecision) => {
    if (busy) return;
    setBusy(d);
    setError(null);
    decide(chatId, b.requestId, d).then(
      () => setBusy(null),
      (e) => {
        setBusy(null);
        setError(asHostError(e).message);
        setShake((n) => n + 1);
      },
    );
  };
  const command = b.prefix !== null;
  // H9g: the real command (the card's `detail`) first; the agent's own description under it,
  // secondary. Hidden characters in either, or in the prefix, are drawn as tokens.
  const detail = b.detail.trim() !== "" ? b.detail : null;
  const said = b.summary.trim() !== "" && b.summary !== b.detail ? b.summary : null;
  const hidden = hasHidden(b.detail, b.summary, b.prefix);
  return (
    <div className={styles.cardRow}>
      <section key={shake} className={cx(styles.card, shake > 0 && styles.shake)} aria-label={`${agentWord.toLowerCase()} asks`}>
        <p className={styles.cardHead}>
          <svg className={styles.cardGlyph} width="20" height="20" viewBox="0 0 20 20" fill="none" aria-hidden="true">
            <circle cx="10" cy="10" r="9" className={styles.cardDisc} />
            <path d="M10 5.6v5.2M10 14.1v.05" className={styles.cardBang} />
          </svg>
          <span>{agentWord} ASKS</span>
          <span className={styles.cardTool}>{b.tool.toUpperCase()}</span>
        </p>
        {detail ? (
          <p className={styles.cardDetail}>
            <span className="sr-only">The command: </span>
            <Marked text={detail} />
          </p>
        ) : (
          <p className={styles.cardSummary}>
            <Marked text={b.summary} />
          </p>
        )}
        {detail && said && (
          <p className={styles.cardSaid}>
            <span className={styles.cardSaidWord}>THE AGENT SAYS</span>
            <span className={styles.cardSaidText}>
              <Marked text={said} />
            </span>
          </p>
        )}
        {hidden && <p className={styles.cardHidden}>{HIDDEN_NOTE}</p>}
        <div className={styles.cardActions}>
          <InkPill icon="check" onClick={() => answer("allow")} disabled={offline || busy !== null} aria-busy={busy === "allow" || undefined}>
            Allow
          </InkPill>
          <button type="button" className={styles.choice} onClick={() => answer("deny")} disabled={offline || busy !== null}>
            Deny
          </button>
          {command && (
            <button type="button" className={styles.choice} onClick={() => answer("always")} disabled={offline || busy !== null} aria-describedby={`${item.id}-adds`}>
              Always allow
            </button>
          )}
        </div>
        {command && (
          <p className={styles.adds} id={`${item.id}-adds`}>
            <span className={styles.addsWord}>ADDS</span>
            <span className={styles.addsPrefix}>
              <Marked text={b.prefix ?? ""} />
            </span>
          </p>
        )}
        {error && (
          <p className={styles.cardError} role="alert">
            {error}
          </p>
        )}
      </section>
    </div>
  );
}

/* ------------------------------------------------------------------ */
/* A failed turn                                                      */
/* ------------------------------------------------------------------ */

/** The turn failed: `FAILED · 0.9S`, the CLI's message (`Retry` is in the turn's actions row). */
export function FailedNote({ body }: { body: Body<"turnEnd"> }) {
  return (
    <div className={styles.footRow}>
      <div className={styles.failed} role="group" aria-label="The turn failed">
        <p className={styles.failedHead}>
          <svg width="14" height="14" viewBox="0 0 14 14" fill="none" aria-hidden="true">
            <circle cx="7" cy="7" r="6" className={styles.failDisc} />
            <path d="M7 3.9v3.6M7 9.9v.05" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" />
          </svg>
          <span>{footerLine(body)}</span>
        </p>
        {body.message && <p className={styles.failedLine}>{body.message}</p>}
      </div>
    </div>
  );
}

/* ------------------------------------------------------------------ */
/* Divider                                                            */
/* ------------------------------------------------------------------ */

export function Divider({ body }: { body: Body<"divider"> }) {
  return (
    <div className={styles.dividerRow}>
      <p className={styles.divider} role="separator" aria-label={body.text}>
        <span className={styles.dividerWords}>{body.text.toUpperCase()}</span>
      </p>
    </div>
  );
}

/* ------------------------------------------------------------------ */
/* Any item                                                           */
/* ------------------------------------------------------------------ */

export const ItemView = memo(function ItemView({
  item,
  chatId,
  offline,
  agentWord,
  cards,
}: {
  item: ChatItem;
  chatId: string;
  offline: boolean;
  agentWord: string;
  cards: boolean;
}) {
  const b = item.body;
  switch (b.kind) {
    case "user":
      return <UserMessage body={b} />;
    case "assistant":
      return <AssistantMessage id={item.id} body={b} />;
    case "tool":
      return <ToolCard body={b} />;
    case "permission":
      return <PermissionCard chatId={chatId} item={item as ChatItem & { body: Body<"permission"> }} offline={offline} agentWord={agentWord} cards={cards} />;
    case "turnEnd":
      // The turn's end is its actions row and summary (turn-view.tsx).
      return null;
    case "divider":
      return <Divider body={b} />;
  }
});
