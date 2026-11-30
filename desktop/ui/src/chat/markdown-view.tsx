// The Markdown subset's tree as React elements (round 5, area G). Only these element types are
// ever made: p, strong, em, code, pre, ul, ol, li, a, blockquote, br, div, span, button (and the
// copy button's svg). Text is always a React text child, so nothing in it is ever HTML; there is
// no `dangerouslySetInnerHTML` anywhere in the chat. A link is an http(s) `href` that opens
// through the shell (`openUrl`), never by the web view itself; one whose words name another
// site shows where it really goes first (security round, H9h).

import { memo, useEffect, useRef, useState, type MouseEvent, type ReactNode } from "react";
import { openUrl } from "../host/actions";
import { copyText } from "../terminals/clipboard";
import { useConfirmOnce } from "../theme/confirm";
import { Icon } from "../theme/parts";
import { inlineText, linkMisleads, realDestination, type Block, type Inline } from "./markdown";
import styles from "./markdown-view.module.css";

export function Inlines({ nodes }: { nodes: readonly Inline[] }): ReactNode {
  return nodes.map((n, i) => {
    switch (n.t) {
      case "text":
        return n.v;
      case "br":
        return <br key={i} />;
      case "code":
        return (
          <code key={i} className={styles.code}>
            {n.v}
          </code>
        );
      case "strong":
        return (
          <strong key={i}>
            <Inlines nodes={n.c} />
          </strong>
        );
      case "em":
        return (
          <em key={i}>
            <Inlines nodes={n.c} />
          </em>
        );
      case "link":
        return <Link key={i} href={n.href} nodes={n.c} />;
    }
  });
}

function open(href: string) {
  void openUrl(href).catch(() => {});
}

/**
 * A link. Its words name a site other than where it goes (H9h, `linkMisleads`): the first click
 * opens nothing and shows the real destination inline, `This link goes to <url>` with `Open it`
 * (through `openUrl`, as any link) and `Cancel` (focus goes there; Escape too).
 */
function Link({ href, nodes }: { href: string; nodes: readonly Inline[] }) {
  const asks = linkMisleads(inlineText(nodes), href);
  const confirm = useConfirmOnce<"open">();
  const click = (e: MouseEvent) => {
    e.preventDefault();
    if (asks) confirm.ask("open");
    else open(href);
  };
  return (
    <>
      <a className={styles.link} href={href} rel="noreferrer noopener" onClick={click} {...(asks ? confirm.trigger("open") : {})}>
        <Inlines nodes={nodes} />
      </a>
      {confirm.asking === "open" && (
        <span className={styles.goes} aria-label="Where this link goes" {...confirm.group}>
          <span className={styles.goesWords}>
            This link goes to <span className={styles.goesUrl}>{realDestination(href)}</span>
          </span>
          <button
            type="button"
            className={styles.goesOpen}
            onClick={() => {
              confirm.cancel();
              open(href);
            }}
          >
            Open it
          </button>
          <button type="button" className={styles.goesCancel} {...confirm.safe("open")} onClick={confirm.cancel}>
            Cancel
          </button>
        </span>
      )}
    </>
  );
}

export function Blocks({ blocks }: { blocks: readonly Block[] }): ReactNode {
  return blocks.map((b, i) => <BlockView key={i} block={b} />);
}

function BlockView({ block: b }: { block: Block }): ReactNode {
  switch (b.t) {
    case "p":
      return (
        <p className={styles.p}>
          <Inlines nodes={b.c} />
        </p>
      );
    case "heading":
      return (
        <p className={styles.heading} data-level={b.level}>
          <strong>
            <Inlines nodes={b.c} />
          </strong>
        </p>
      );
    case "code":
      return <CodeBlock lang={b.lang} text={b.text} open={b.open} />;
    case "quote":
      return (
        <blockquote className={styles.quote}>
          <Blocks blocks={b.c} />
        </blockquote>
      );
    case "list": {
      const items = b.items.map((item, i) => (
        <li key={i} className={styles.li}>
          <Blocks blocks={item} />
        </li>
      ));
      return b.ordered ? (
        <ol className={styles.ol} start={b.start === 1 ? undefined : b.start}>
          {items}
        </ol>
      ) : (
        <ul className={styles.ul}>{items}</ul>
      );
    }
  }
}

/**
 * A settled chunk: its blocks never change, so it renders once; scrolled out of view the browser
 * skips its layout and paint (`content-visibility`), so a long reply grows cheaply.
 */
export const Chunk = memo(function Chunk({ blocks }: { blocks: readonly Block[] }) {
  return (
    <div className={styles.chunk}>
      <Blocks blocks={blocks} />
    </div>
  );
});

/** The growing tail of a reply (parsed again each frame). */
export function Tail({ blocks, caret }: { blocks: readonly Block[]; caret?: ReactNode }) {
  const last = blocks[blocks.length - 1];
  if (!last) return caret ?? null;
  // The caret sits at the end of the last line when that is a paragraph.
  const inline = last.t === "p";
  return (
    <div className={styles.tail}>
      <Blocks blocks={inline ? blocks.slice(0, -1) : blocks} />
      {inline ? (
        <p className={styles.p}>
          <Inlines nodes={last.c} />
          {caret}
        </p>
      ) : (
        caret
      )}
    </div>
  );
}

/** Fenced code: the language in mono, `Copy`, the text in mono with its own horizontal scroll. */
export function CodeBlock({ lang, text, open = false }: { lang: string; text: string; open?: boolean }) {
  const [copied, setCopied] = useState<"ok" | "failed" | null>(null);
  const timer = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  const copy = () => {
    void copyText(text).then((ok) => {
      setCopied(ok ? "ok" : "failed");
      window.clearTimeout(timer.current);
      timer.current = window.setTimeout(() => setCopied(null), 1600);
    });
  };
  return (
    <div className={styles.block} data-open={open || undefined}>
      <div className={styles.bar}>
        <span className={styles.lang}>{lang ? lang.toUpperCase().slice(0, 24) : "CODE"}</span>
        <button type="button" className={styles.copy} onClick={copy} aria-label={lang ? `Copy the ${lang} code` : "Copy the code"}>
          {copied === "ok" ? <Icon name="check" size={12} /> : <Icon name="copy" size={12} />}
          <span aria-live="polite">{copied === "ok" ? "Copied" : copied === "failed" ? "Not copied" : "Copy"}</span>
        </button>
      </div>
      <pre className={styles.pre} tabIndex={0} aria-label={lang ? `${lang} code` : "Code"}>
        <code>{text}</code>
      </pre>
    </div>
  );
}
