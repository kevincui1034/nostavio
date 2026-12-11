// Home's "Start something", always there and last: first the one thing that stops anything
// from being launched (no agent ready, Chrome missing or not set up) with its button, then the
// deck's `Paste a job link`, then up to three strong matches the user has not acted on (the
// Jobs row's icon, role, `company · place`, fit bars, `Open` and `Launch`), and `All jobs`.
// Chrome's set-up is on the host PC only: from a paired PC it stays, disabled, with `ON THAT PC
// ONLY` (the host refuses it there). Launch is allowed from a paired PC (the host queues it on
// that PC, as the Jobs page does).

import { useState, type ReactNode } from "react";
import { LONG, launchJobs, setupChrome } from "../host/actions";
import { openLink } from "../host/links";
import { refreshAgents } from "../host/actions-chat";
import type { JobCard } from "../host/gen";
import { useLong, type Loadable } from "../host/store";
import { asHostError } from "../host/transport";
import { launchOutcome } from "../jobs/actions-bar.logic";
import { FitBars } from "../jobs/job-row";
import { navigate } from "../shell/router";
import { CompanyIcon } from "../theme/company-icon";
import { LongCall, ThatPcOnly } from "../theme/parts";
import type { Blocker } from "./blocks.logic";
import { PasteBar } from "./paste-bar";
import { Block, TextLink } from "./sections";
import styles from "./start.module.css";

const CHROME_URL = "https://www.google.com/chrome/";

export function StartBlock({ blocker, remote, matches }: { blocker: Blocker | null; remote: boolean; matches: Loadable<JobCard[]> }) {
  return (
    <Block id="home-start" title="START SOMETHING" end={<TextLink onClick={() => navigate({ view: "jobs", key: null })}>All jobs</TextLink>}>
      <div className={styles.body}>
        {blocker && <BlockerLine blocker={blocker} remote={remote} />}
        <PasteBar />
        {matches.status === "ready" && matches.value.length > 0 && (
          <ul className={styles.matches} aria-label="Strong matches">
            {matches.value.map((card) => (
              <Match key={card.key} card={card} />
            ))}
          </ul>
        )}
      </div>
    </Block>
  );
}

function BlockerLine({ blocker, remote }: { blocker: Blocker; remote: boolean }) {
  const chrome = useLong(LONG.chrome);
  const [looking, setLooking] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const where = remote ? "that PC" : "this PC";

  const find = () => {
    setLooking(true);
    setError(null);
    refreshAgents().then(
      () => setLooking(false),
      (e: unknown) => {
        setLooking(false);
        setError(asHostError(e).message);
      },
    );
  };

  let line: string;
  let control: ReactNode;
  switch (blocker.kind) {
    case "agent":
      line = `No agent is ready on ${where}, so nothing can be launched yet.`;
      control = (
        <button type="button" className={styles.fix} onClick={find} disabled={looking} aria-busy={looking || undefined}>
          {looking ? "Looking" : "Find agents"}
        </button>
      );
      break;
    case "chromeMissing":
      line = `Chrome is not on ${where}, so nothing can be launched yet.`;
      control = remote ? (
        <>
          <button type="button" className={styles.fix} disabled>
            Get Chrome
          </button>
          <ThatPcOnly />
        </>
      ) : (
        <button type="button" className={styles.fix} onClick={() => void openLink(CHROME_URL)}>
          Get Chrome
        </button>
      );
      break;
    case "chromeSetup":
      line = `Chrome is not set up for applying on ${where} yet, so nothing can be launched.`;
      control = remote ? (
        <>
          <button type="button" className={styles.fix} disabled>
            Set up Chrome
          </button>
          <ThatPcOnly />
        </>
      ) : chrome.seconds !== null ? (
        <LongCall word="SETTING UP" seconds={chrome.seconds} />
      ) : (
        <button type="button" className={styles.fix} onClick={() => void setupChrome()}>
          Set up Chrome
        </button>
      );
      break;
  }
  const failed = error ?? (blocker.kind === "chromeSetup" && chrome.seconds === null ? chrome.failed : null);

  return (
    <div className={styles.blocker} data-blocker={blocker.kind}>
      <p className={styles.blockerLine}>{line}</p>
      <div className={styles.blockerAct}>{control}</div>
      {failed && (
        <p className={styles.fail} role="alert">
          {failed}
        </p>
      )}
    </div>
  );
}

function Match({ card }: { card: JobCard }) {
  const [state, setState] = useState<{ kind: "idle" } | { kind: "busy" } | { kind: "ask"; reason: string } | { kind: "on"; appId: string } | { kind: "refused"; reason: string }>({ kind: "idle" });
  const where = [card.company, card.location].filter(Boolean).join(" · ");
  const spoken = `${card.company}, ${card.role}`;

  const launch = async (again: boolean) => {
    setState({ kind: "busy" });
    try {
      const out = launchOutcome(await launchJobs([card.key], "jobs"), again);
      if (out.kind === "launched") setState({ kind: "on", appId: out.app.id });
      else if (out.kind === "ask") setState({ kind: "ask", reason: out.reason });
      else if (out.kind === "refused") setState({ kind: "refused", reason: out.reason });
      else setState({ kind: "idle" });
    } catch (e) {
      setState({ kind: "refused", reason: asHostError(e).message });
    }
  };

  return (
    <li className={styles.match}>
      <CompanyIcon id={card.companyId} name={card.company} etag={card.iconEtag} size={32} className={styles.icon} />
      <span className={styles.text}>
        <span className={styles.role} title={card.role}>
          {card.role}
        </span>
        <span className={styles.where} title={where}>
          {where}
        </span>
      </span>
      <span className={styles.foot}>
        <FitBars fit={card.fit} />
        <span className={styles.fitWord}>FIT {card.fit} OF 4</span>
        <span className={styles.acts}>
          <button type="button" className={styles.link} onClick={() => navigate({ view: "jobs", key: card.key })} aria-label={`Open, ${spoken}`}>
            Open
          </button>
          {state.kind === "on" ? (
            <button type="button" className={styles.onDeck} onClick={() => navigate({ view: "deck", appId: state.appId })} aria-label={`On the deck, open ${spoken}`}>
              ON DECK
            </button>
          ) : state.kind === "ask" ? (
            <button type="button" className={styles.fix} onClick={() => void launch(true)} aria-label={`Launch again, ${spoken}`}>
              Launch again
            </button>
          ) : (
            <button
              type="button"
              className={styles.fix}
              onClick={() => void launch(false)}
              disabled={state.kind === "busy"}
              aria-busy={state.kind === "busy" || undefined}
              aria-label={`Launch, ${spoken}`}
            >
              Launch
            </button>
          )}
        </span>
      </span>
      {(state.kind === "ask" || state.kind === "refused") && (
        <p className={styles.reason} role="status">
          {state.reason}
        </p>
      )}
    </li>
  );
}
