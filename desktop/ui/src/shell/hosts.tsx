// The host switcher (design spec sections 6 and 14), owned by area 4 (`shell/hosts*`): a glass
// popover under the top bar's host chip. `This PC` and the saved PCs (name, address in mono, a
// dot on the one in use, `Forget` with one inline confirm), then `Connect to another PC`: the
// address and the one-time code, the ink pill `Pair`, `WAITING FOR THAT PC` with `Cancel`, and
// the switch. Failures in plain words. A revoked device reads `REVOKED BY THAT PC` (the window
// is already back on This PC). Esc closes (focus returns to the chip); ↑/↓ move between hosts.
//
// Uses: useConn() · actions.listHosts / switchHost / forgetHost / pairWithPc.
// Demo flags: `hosts=popover|connect|waiting|revoked|declined|expired|unreachable` (the mock
// lists Studio PC and Attic laptop; the code `48213907` pairs).

import { useEffect, useRef, useState, type FormEvent, type KeyboardEvent } from "react";
import { cancelPairing, forgetHost, listHosts, pairWithPc, switchHost } from "../host/actions";
import { flag } from "../host/boot";
import { useConn } from "../host/store";
import { asHostError, type HostEntry } from "../host/transport";
import { useConfirmOnce } from "../theme/confirm";
import { Icon, InkPill, cx } from "../theme/parts";
import { checkAddr, cleanCode, nextRow, pairFailure } from "./hosts-model";
import styles from "./hosts.module.css";

export type HostSwitcherProps = { onClose: () => void };

type Mode = { kind: "list" } | { kind: "form" } | { kind: "waiting"; addr: string };

const DEMO_WAIT_ADDR = "100.64.0.9:7420";

function initialMode(): Mode {
  const f = flag("hosts");
  if (f === "connect") return { kind: "form" };
  if (f === "waiting") return { kind: "waiting", addr: DEMO_WAIT_ADDR };
  return { kind: "list" };
}

export function HostSwitcher({ onClose }: HostSwitcherProps) {
  const { host, revokedBy } = useConn();
  const [hosts, setHosts] = useState<HostEntry[] | null>(null);
  const [mode, setMode] = useState<Mode>(initialMode);
  const [addr, setAddr] = useState("");
  const [code, setCode] = useState("");
  const [error, setError] = useState<{ field: "addr" | "code" | "pair"; text: string } | null>(null);
  // `Forget` turns into `Confirm` / `Cancel` (focus on Cancel; Escape goes back, not out).
  const confirm = useConfirmOnce<string>();
  const [busy, setBusy] = useState<string | null>(null);
  const ref = useRef<HTMLDivElement>(null);
  const listRef = useRef<HTMLUListElement>(null);
  /** Bumped by Cancel: a pairing that answers later is ignored here. */
  const attempt = useRef(0);

  useEffect(() => {
    let live = true;
    listHosts().then(
      (h) => live && setHosts(h),
      () => live && setHosts([]),
    );
    return () => {
      live = false;
    };
  }, []);

  // Focus: the host in use when the list opens; the address field in the form.
  useEffect(() => {
    if (mode.kind !== "list" || hosts === null) return;
    const rows = Array.from(listRef.current?.querySelectorAll<HTMLButtonElement>("[data-host]:not(:disabled)") ?? []);
    (rows.find((r) => r.dataset.on !== undefined) ?? rows[0])?.focus({ preventScroll: true });
  }, [mode.kind, hosts]);

  // Esc and an outside click close it.
  useEffect(() => {
    const onKey = (e: globalThis.KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented) return;
      e.preventDefault();
      onClose();
    };
    const onDown = (e: PointerEvent) => {
      const el = ref.current;
      if (el && !el.contains(e.target as Node) && !(e.target as Element).closest?.("[aria-haspopup=dialog]")) onClose();
    };
    document.addEventListener("keydown", onKey, true);
    document.addEventListener("pointerdown", onDown, true);
    return () => {
      document.removeEventListener("keydown", onKey, true);
      document.removeEventListener("pointerdown", onDown, true);
    };
  }, [onClose]);

  const use = async (id: string) => {
    setBusy(id);
    try {
      setHosts(await switchHost(id));
      onClose();
    } catch (e) {
      setError({ field: "pair", text: asHostError(e).message });
    } finally {
      setBusy(null);
    }
  };

  const forget = async (id: string) => {
    setBusy(id);
    try {
      setHosts(await forgetHost(id));
      confirm.cancel();
    } catch (e) {
      setError({ field: "pair", text: asHostError(e).message });
    } finally {
      setBusy(null);
    }
  };

  const pair = async (e: FormEvent<HTMLFormElement>) => {
    e.preventDefault();
    const a = checkAddr(addr);
    if (!a.ok) {
      setError({ field: "addr", text: a.reason });
      return;
    }
    const c = cleanCode(code);
    if (!c) {
      setError({ field: "code", text: "Type the code shown on that PC" });
      return;
    }
    setError(null);
    const mine = ++attempt.current;
    setMode({ kind: "waiting", addr: a.addr });
    try {
      await pairWithPc(a.addr, c);
      if (mine !== attempt.current) return;
      onClose();
    } catch (err) {
      if (mine !== attempt.current) return;
      setError({ field: "pair", text: pairFailure(asHostError(err)) });
      setMode({ kind: "form" });
    }
  };

  const onListKey = (e: KeyboardEvent<HTMLUListElement>) => {
    const rows = Array.from(listRef.current?.querySelectorAll<HTMLButtonElement>("[data-host]:not(:disabled)") ?? []);
    const at = rows.findIndex((r) => r === document.activeElement);
    if (at < 0) return;
    const next = nextRow(e.key, at, rows.length);
    if (next === null) return;
    e.preventDefault();
    rows[next]?.focus();
  };

  const local = host.kind === "local";
  const saved = hosts ?? [];

  return (
    <div ref={ref} className={styles.pop} role="dialog" aria-label="Hosts">
      {revokedBy && (
        <p className={styles.revoked} role="status">
          <Icon name="lock" size={14} />
          <span>
            REVOKED BY THAT PC
            <span className={styles.revokedName}>{revokedBy.toUpperCase()} · BACK ON THIS PC</span>
          </span>
        </p>
      )}

      {mode.kind === "list" && (
        <>
          <p className={styles.eyebrow}>HOSTS</p>
          <ul ref={listRef} className={styles.list} onKeyDown={onListKey}>
            <li className={styles.item}>
              <button
                type="button"
                data-host=""
                data-on={local ? "" : undefined}
                className={styles.row}
                aria-current={local ? "true" : undefined}
                onClick={() => (local ? onClose() : void use("local"))}
              >
                <span className={cx(styles.dot, local && styles.dotOn)} aria-hidden="true" />
                <span className={styles.text}>
                  <span className={styles.name}>This PC</span>
                  <span className={styles.addr}>LOCAL</span>
                </span>
                {local && <span className={styles.inUse}>IN USE</span>}
              </button>
            </li>
            {saved.map((h) => {
              const on = !local && h.active;
              return (
                <li key={h.id} className={styles.item}>
                  <button
                    type="button"
                    data-host=""
                    data-on={on ? "" : undefined}
                    className={styles.row}
                    aria-current={on ? "true" : undefined}
                    disabled={h.revoked || busy === h.id}
                    onClick={() => (on ? onClose() : void use(h.id))}
                  >
                    <span className={cx(styles.dot, on && styles.dotOn, h.revoked && styles.dotRevoked)} aria-hidden="true" />
                    <span className={styles.text}>
                      <span className={styles.name}>{h.name}</span>
                      <span className={styles.addr}>{h.revoked ? "REVOKED" : h.addr}</span>
                    </span>
                    {on && <span className={styles.inUse}>IN USE</span>}
                  </button>
                  {confirm.asking === h.id ? (
                    <span className={styles.confirm} aria-label={`Forget ${h.name}?`} {...confirm.group}>
                      <button type="button" className={cx(styles.mini, styles.miniInk)} disabled={busy === h.id} onClick={() => void forget(h.id)}>
                        Confirm
                      </button>
                      <button type="button" className={styles.mini} {...confirm.safe(h.id)} onClick={confirm.cancel}>
                        Cancel
                      </button>
                    </span>
                  ) : (
                    <button type="button" className={styles.forget} aria-label={`Forget ${h.name}`} {...confirm.trigger(h.id)} onClick={() => confirm.ask(h.id)}>
                      Forget
                    </button>
                  )}
                </li>
              );
            })}
          </ul>
          {error?.field === "pair" && <p className={styles.error}>{error.text}</p>}
          <button
            type="button"
            className={styles.connect}
            onClick={() => {
              setError(null);
              setMode({ kind: "form" });
            }}
          >
            <Icon name="plus" size={14} />
            Connect to another PC
          </button>
        </>
      )}

      {mode.kind === "form" && (
        <form className={styles.form} onSubmit={pair} noValidate>
          <p className={styles.eyebrow}>CONNECT TO ANOTHER PC</p>
          <label className={styles.field}>
            <span className={styles.label}>ADDRESS</span>
            <input
              className={cx(styles.input, error?.field === "addr" && styles.inputBad)}
              placeholder="100.64.0.7:7420"
              autoComplete="off"
              spellCheck={false}
              autoFocus
              value={addr}
              aria-invalid={error?.field === "addr" || undefined}
              onChange={(e) => setAddr(e.target.value)}
            />
          </label>
          <label className={styles.field}>
            <span className={styles.label}>ONE-TIME CODE</span>
            <input
              className={cx(styles.input, styles.codeInput, error?.field === "code" && styles.inputBad)}
              placeholder="8 digits"
              inputMode="numeric"
              autoComplete="one-time-code"
              spellCheck={false}
              value={code}
              aria-invalid={error?.field === "code" || undefined}
              onChange={(e) => setCode(e.target.value)}
            />
          </label>
          {error && (
            <p className={styles.fail} role="alert">
              <Icon name="cross" size={13} />
              {error.text}
            </p>
          )}
          <div className={styles.actions}>
            <InkPill type="submit">Pair</InkPill>
            <button
              type="button"
              className={styles.back}
              onClick={() => {
                setError(null);
                setMode({ kind: "list" });
              }}
            >
              Back
            </button>
          </div>
        </form>
      )}

      {mode.kind === "waiting" && (
        <div className={styles.waiting}>
          <span className={styles.orbit} aria-hidden="true">
            <span className={styles.orbitDot} />
          </span>
          <div className={styles.waitText}>
            <p className={styles.waitWord} role="status">
              WAITING FOR THAT PC
            </p>
            <p className={styles.addr}>{mode.addr}</p>
            <p className={styles.waitLine}>Accept it on that PC.</p>
          </div>
          <button
            type="button"
            className={styles.back}
            autoFocus
            onClick={() => {
              attempt.current++;
              void cancelPairing().catch(() => {});
              setMode({ kind: "form" });
            }}
          >
            Cancel
          </button>
        </div>
      )}
    </div>
  );
}
