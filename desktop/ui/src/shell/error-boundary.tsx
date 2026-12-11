// The error boundary: a page that throws while drawing no longer blanks the window. Two places
// use it. Around each view (shell.tsx `ViewHost`): the top bar, the other views and the update
// card go on working, and the page says so with `Try again` and `Back to Home`. Around the whole
// app (main.tsx): the last resort, with the window's own controls and `Reload`. The error goes to
// the console; the words are error-boundary.logic.ts.

import { Component, type ErrorInfo, type ReactNode } from "react";
import { WindowControls, dragRegion, frameAttr } from "../theme/window-controls";
import { boundaryWords, caught, type BoundaryAction, type BoundaryScope } from "./error-boundary.logic";
import { navigate } from "./router";
import styles from "./error-boundary.module.css";

type Props = {
  scope: BoundaryScope;
  /** The view this boundary is around (`home`: `Back to Home` would lead nowhere). */
  view?: string;
  children: ReactNode;
};

type State = { failed: boolean; detail: string };

export class ErrorBoundary extends Component<Props, State> {
  state: State = { failed: false, detail: "" };

  static getDerivedStateFromError(error: unknown): State {
    return caught(error);
  }

  componentDidCatch(error: unknown, info: ErrorInfo) {
    console.error(`[nostavio] ${this.props.scope} failed to draw${this.props.view ? ` (${this.props.view})` : ""}`, error, info.componentStack);
  }

  private run = (id: BoundaryAction) => {
    if (id === "reload") window.location.reload();
    // The failed view leaves with the route; it is mounted afresh when the user comes back.
    else if (id === "home") navigate({ view: "home" });
    else this.setState({ failed: false, detail: "" });
  };

  render() {
    if (!this.state.failed) return this.props.children;
    const { scope, view } = this.props;
    const words = boundaryWords(scope, view === "home");
    const message = (
      <div className={styles.message} role="alert">
        <p className={styles.eyebrow}>SOMETHING WENT WRONG</p>
        <h1 className={styles.title}>{words.title}</h1>
        <p className={styles.line}>{words.line}</p>
        <p className={styles.actions}>
          {words.actions.map((a, i) => (
            <button key={a.id} type="button" className={styles.action} data-first={i === 0 || undefined} onClick={() => this.run(a.id)}>
              {a.label}
            </button>
          ))}
        </p>
        <p className={styles.detail}>{this.state.detail}</p>
      </div>
    );
    if (scope === "view") return <div className={styles.view}>{message}</div>;
    return (
      <div className={styles.window}>
        <header className={styles.bar} {...frameAttr()} {...dragRegion()}>
          <span className={styles.name}>Nostavio</span>
          <WindowControls />
        </header>
        <div className={styles.view}>{message}</div>
      </div>
    );
  }
}
