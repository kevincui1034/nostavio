// Three example prompts as quiet buttons (round 5, area G): picking one fills the composer.

import styles from "./examples.module.css";

export const EXAMPLES: readonly { label: string; text: string }[] = [
  { label: "What changed in this folder this week?", text: "What changed in this folder this week?" },
  { label: "Explain this project to me", text: "Explain this project to me" },
  { label: "Help me write a bullet about …", text: "Help me write a bullet about " },
];

export function Examples({ onPick }: { onPick: (text: string) => void }) {
  return (
    <div className={styles.wrap}>
      <p className={styles.eyebrow} id="chat-examples">
        TRY
      </p>
      <ul className={styles.list} aria-labelledby="chat-examples">
        {EXAMPLES.map((e) => (
          <li key={e.label}>
            <button type="button" className={styles.example} onClick={() => onPick(e.text)}>
              <span>{e.label}</span>
              <svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                <path d="M2.5 8h10.5M9 3.75 13.25 8 9 12.25" />
              </svg>
            </button>
          </li>
        ))}
      </ul>
    </div>
  );
}
