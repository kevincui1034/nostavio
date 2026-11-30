// Settings › Applying › ANSWERED FOR YOU (round 7): shown while Answers is Automatic. What
// Automatic mode answers for you on a form: willingness questions it recognises (Basic), the
// form's own decline option on self-identification, and the willingness topics one by one
// (Advanced). Saved as the whole settings object, as every block on the page. A fact about you
// is never answered for you; the block's foot says so.

import { useEffect, useState } from "react";
import { getRules, heldRules } from "../host/actions-rules";
import type { RulesView } from "../host/gen";
import { Segmented, Toggle } from "./controls";
import { Row, Section } from "./frame";
import { Advanced } from "./level";
import { afyOf, afyShown, changedRows, topicLine, topicOn, topicsOf, withAfy, withTopic } from "./answers-for-you.logic";
import type { Kit } from "./sections";
import styles from "./answers-for-you.module.css";
import { WHEN_AUTOMATIC, useWhenHint } from "./when-hint";

export function AnswersForYouSection({ s, marks, save }: Kit) {
  const [rules, setRules] = useState<RulesView | null>(() => heldRules());
  const shown = afyShown(s);
  useEffect(() => {
    if (!shown) return;
    let live = true;
    getRules().then(
      (v) => live && setRules(v),
      () => {},
    );
    return () => {
      live = false;
    };
  }, [shown]);
  const hint = useWhenHint();
  // Round 7 correction: a search hit on a row of this block while Answers is Ask me lands on
  // Answers; one quiet line under it says when the block shows.
  if (!shown) return hint === "applying" ? <p className={styles.whenHint}>{WHEN_AUTOMATIC}</p> : null;
  const a = afyOf(s);
  const topics = topicsOf(rules?.effective.willingnessTopics);
  const changed = changedRows(a);
  return (
    <Section id="answersForYou" title="ANSWERED FOR YOU" mark={marks.answersForYou} foot="A FACT ABOUT YOU IS NEVER ANSWERED FOR YOU: IT IS ASKED ONCE, THEN REMEMBERED">
      <Row row="afy-willingness" name="Willingness questions" note={<p className={styles.line}>On call, travel, overtime, a background check: the favourable answer, listed for you to check before you approve.</p>}>
        <Segmented
          label="Willingness questions"
          value={a.willingness}
          options={[
            { value: "sayYes", label: "Say yes" },
            { value: "ask", label: "Ask me" },
          ]}
          onChange={(v) => save("answersForYou", withAfy(s, { willingness: v }))}
        />
      </Row>
      <Advanced rows={["afy-self-id", "afy-topics"]} changed={changed}>
        <Row row="afy-self-id" name="Self-identification" note={<p className={styles.line}>Gender, ethnicity, veteran status, disability, when you have not answered: the form's own decline option.</p>}>
          <Segmented
            label="Self-identification"
            value={a.selfIdentify}
            options={[
              { value: "decline", label: "Decline" },
              { value: "ask", label: "Ask me" },
            ]}
            onChange={(v) => save("answersForYou", withAfy(s, { selfIdentify: v }))}
          />
        </Row>
        <div className={styles.topics} data-row="afy-topics" role="group" aria-label="Topics">
          <div className={styles.topicsHead}>
            <span>Topics</span>
            <span className={styles.hint}>{a.willingness === "ask" ? "OFF WHILE WILLINGNESS IS ASK ME" : "FAVOURABLE ANSWER"}</span>
          </div>
          {topics.length === 0 ? (
            <p className={styles.empty}>{rules ? "NO TOPICS" : "LOADING"}</p>
          ) : (
            <ul className={styles.list}>
              {topics.map((t) => {
                const line = topicLine(t);
                return (
                  <li key={t.id} className={styles.topic} data-off={!topicOn(a, t.id) || a.willingness === "ask" || undefined}>
                    <span className={styles.topicName}>{line.name}</span>
                    <span className={styles.answer}>{line.answer}</span>
                    <Toggle label={line.name} on={topicOn(a, t.id)} onChange={(on) => save("answersForYou", withTopic(s, t.id, on))} />
                  </li>
                );
              })}
            </ul>
          )}
        </div>
      </Advanced>
    </Section>
  );
}
