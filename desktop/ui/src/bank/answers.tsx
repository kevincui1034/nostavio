// Bank › Answers: the answer library as rows (question, the answer edited in place, a scope tag
// `EVERYWHERE` / a country / an employer, a kind tag `FACT` / `WRITTEN`, `Remove`) with a search.

import { useId, useState } from "react";
import { removeAnswer, setAnswer } from "../host/actions";
import type { LibraryAnswer } from "../host/gen";
import { asHostError } from "../host/transport";
import { Tag } from "../theme/parts";
import { kindLabel, matchesAnswer, scopeLabel } from "./model";
import { EditText, Failure, Mono, SheetEmpty, SheetHead, TextButton } from "./parts";
import styles from "./answers.module.css";

export function AnswersSheet({ library }: { library: LibraryAnswer[] }) {
  const uid = useId();
  const [query, setQuery] = useState("");
  const rows = library.filter((a) => matchesAnswer(a, query));

  return (
    <div className={styles.sheet}>
      <SheetHead label="ANSWERS" count={library.length}>
        {library.length > 0 && (
          <div className={styles.search}>
            <svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" aria-hidden="true">
              <circle cx="7" cy="7" r="4.75" />
              <path d="m10.5 10.5 3.25 3.25" />
            </svg>
            <label htmlFor={`${uid}-q`} className={styles.hidden}>
              Search answers
            </label>
            <input
              id={`${uid}-q`}
              type="search"
              className={styles.searchInput}
              placeholder="Search"
              value={query}
              autoComplete="off"
              spellCheck={false}
              onChange={(e) => setQuery(e.target.value)}
            />
          </div>
        )}
      </SheetHead>

      {library.length === 0 ? (
        <SheetEmpty title="NO ANSWERS YET" line="Saved when you answer a question." />
      ) : rows.length === 0 ? (
        <SheetEmpty title="NO MATCH" />
      ) : (
        <ul className={styles.rows}>
          {rows.map((a) => (
            <Row key={a.id} answer={a} />
          ))}
        </ul>
      )}
    </div>
  );
}

function Row({ answer }: { answer: LibraryAnswer }) {
  const [error, setError] = useState<string | null>(null);
  return (
    <li className={styles.row}>
      <div className={styles.top}>
        <p className={styles.question}>{answer.question}</p>
        <span className={styles.tags}>
          <Tag>{scopeLabel(answer.scope)}</Tag>
          <Tag tone={answer.kind === "narrative" ? "cobalt" : "plain"}>{kindLabel(answer.kind)}</Tag>
        </span>
      </div>
      <div className={styles.bottom}>
        <EditText
          className={styles.answer}
          value={answer.answer}
          label="Edit answer"
          multiline={answer.kind === "narrative"}
          onSave={(next) => setAnswer({ ...answer, answer: next, confirmed: true })}
        />
        <TextButton
          onClick={() => {
            setError(null);
            void removeAnswer(answer).catch((e: unknown) => setError(asHostError(e).message));
          }}
        >
          Remove
        </TextButton>
      </div>
      {!answer.confirmed && <Mono tone="muted">NOT CONFIRMED</Mono>}
      {error && <Failure>{error}</Failure>}
    </li>
  );
}
