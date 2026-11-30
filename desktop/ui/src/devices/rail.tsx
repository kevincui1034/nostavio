// The Devices rail (the manifest's place and width): a tally of two cells, one row per device,
// and the ink pill `Pair a device` in the dock's place. Selecting a row shows `Revoke`, which
// asks once inline (`Confirm` / `Cancel`). ↑/↓ move focus between rows; hover or focus lifts
// that device's dart on the orbit.

import { useRef, useState, type KeyboardEvent } from "react";
import type { Device, DeviceKind } from "../host/gen";
import { useConfirmOnce } from "../theme/confirm";
import { cx, InkPill, ThatPcOnly } from "../theme/parts";
import { detailLabel, freshness, lastSeenLabel, moveIndex, type Freshness } from "./model";
import styles from "./rail.module.css";

export type RailProps = {
  devices: Device[];
  now: number;
  loading: boolean;
  error: string | null;
  paired: number;
  seenToday: number;
  selectedId: string | null;
  /** A paired device may not pair or revoke (`ON THAT PC ONLY`). */
  remote: boolean;
  pairing: boolean;
  pairError: string | null;
  onSelect: (id: string | null) => void;
  onHover: (id: string | null) => void;
  onRevoke: (id: string) => Promise<void>;
  onPair: () => void;
};

export function Rail(props: RailProps) {
  const { devices, now, loading, error, paired, seenToday, selectedId, remote, pairing, pairError, onSelect, onHover, onRevoke, onPair } = props;
  const listRef = useRef<HTMLUListElement>(null);

  const onKeyDown = (e: KeyboardEvent<HTMLUListElement>) => {
    const rows = Array.from(listRef.current?.querySelectorAll<HTMLButtonElement>("[data-row]") ?? []);
    const at = rows.findIndex((r) => r === document.activeElement);
    if (at < 0) return;
    const next = moveIndex(e.key, at, rows.length);
    if (next === null) return;
    e.preventDefault();
    rows[next]?.focus();
  };

  return (
    <div className={styles.root}>
      <div className={styles.tally}>
        <Cell n={paired} label="PAIRED" />
        <Cell n={seenToday} label="SEEN TODAY" />
      </div>

      <div className={styles.list}>
        {loading && <p className={styles.none}>LOADING</p>}
        {error && <p className={styles.none}>{error}</p>}
        {!loading && !error && devices.length === 0 && (
          <p className={styles.ghostRow}>
            <span className={styles.ghostGlyph} aria-hidden="true" />
            NO DEVICES YET
          </p>
        )}
        {devices.length > 0 && (
          <ul ref={listRef} className={styles.rows} onKeyDown={onKeyDown} aria-label="Paired devices">
            {devices.map((d) => (
              <Row
                key={d.id}
                device={d}
                now={now}
                selected={d.id === selectedId}
                remote={remote}
                onSelect={onSelect}
                onHover={onHover}
                onRevoke={onRevoke}
              />
            ))}
          </ul>
        )}
      </div>

      <div className={styles.dock}>
        {remote ? (
          <div className={styles.remote}>
            <InkPill disabled>Pair a device</InkPill>
            <ThatPcOnly />
          </div>
        ) : (
          <InkPill icon="plus" data-pair="" onClick={onPair} disabled={pairing}>
            {pairing ? "Starting" : "Pair a device"}
          </InkPill>
        )}
        {pairError && <p className={styles.error}>{pairError}</p>}
      </div>
    </div>
  );
}

function Cell({ n, label }: { n: number; label: string }) {
  return (
    <div className={styles.cell}>
      <span className={styles.num}>{n}</span>
      <span className={styles.label}>{label}</span>
    </div>
  );
}

function Row({
  device,
  now,
  selected,
  remote,
  onSelect,
  onHover,
  onRevoke,
}: {
  device: Device;
  now: number;
  selected: boolean;
  remote: boolean;
  onSelect: (id: string | null) => void;
  onHover: (id: string | null) => void;
  onRevoke: (id: string) => Promise<void>;
}) {
  const fresh = freshness(device, now);
  // `Revoke` turns into `Confirm` / `Cancel` (focus on Cancel; Escape goes back).
  const confirm = useConfirmOnce<"revoke">();
  const asking = confirm.asking === "revoke";
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState<string | null>(null);

  const revoke = async () => {
    setBusy(true);
    setFailed(null);
    try {
      await onRevoke(device.id);
      confirm.cancel();
    } catch (e) {
      setFailed(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const open = selected && !device.revoked;
  return (
    <li className={styles.item} data-open={open || undefined}>
      <button
        type="button"
        data-row=""
        className={styles.row}
        aria-current={selected ? "true" : undefined}
        aria-expanded={device.revoked ? undefined : selected}
        onClick={() => {
          confirm.cancel();
          onSelect(selected ? null : device.id);
        }}
        onPointerEnter={() => onHover(device.id)}
        onPointerLeave={() => onHover(null)}
        onFocus={() => onHover(device.id)}
        onBlur={() => onHover(null)}
      >
        <span className={styles.inner}>
          <KindGlyph kind={device.kind} fresh={fresh} />
          <span className={styles.text}>
            <span className={styles.name}>{device.name}</span>
            <span className={styles.detail}>{detailLabel(device)}</span>
          </span>
          <span className={cx(styles.seen, fresh === "fresh" && styles.seenFresh)}>{lastSeenLabel(device, now)}</span>
        </span>
      </button>
      {open && (
        <div className={styles.actions}>
          {remote ? (
            <>
              <button type="button" className={styles.action} disabled>
                Revoke
              </button>
              <ThatPcOnly />
            </>
          ) : asking ? (
            <span className={styles.askGroup} aria-label={`Revoke ${device.name}?`} {...confirm.group}>
              <span className={styles.ask}>REVOKE {device.name.toUpperCase()}?</span>
              <button type="button" className={cx(styles.action, styles.confirm)} disabled={busy} onClick={() => void revoke()}>
                Confirm
              </button>
              <button type="button" className={styles.action} disabled={busy} {...confirm.safe("revoke")} onClick={confirm.cancel}>
                Cancel
              </button>
            </span>
          ) : (
            <button type="button" className={styles.action} {...confirm.trigger("revoke")} onClick={() => confirm.ask("revoke")}>
              Revoke
            </button>
          )}
          {failed && <span className={styles.error}>{failed}</span>}
        </div>
      )}
    </li>
  );
}

/** A small device glyph: phone, laptop (a Windows PC or a Mac: no brand marks) or a generic slate;
 * fresh carries a cobalt dot. */
function KindGlyph({ kind, fresh }: { kind: DeviceKind; fresh: Freshness }) {
  return (
    <span className={styles.glyph} data-fresh={fresh} aria-hidden="true">
      <svg width="26" height="26" viewBox="0 0 26 26" fill="none" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
        {kind === "iphone" ? (
          <>
            <rect x="8.25" y="4.25" width="9.5" height="17.5" rx="2.25" />
            <path d="M11.5 18.75h3" />
          </>
        ) : kind === "windows" || kind === "mac" ? (
          <>
            <rect x="5.25" y="6.25" width="15.5" height="10.5" rx="1.5" />
            <path d="M3.75 19.75h18.5" />
          </>
        ) : (
          <>
            <rect x="6.25" y="4.75" width="13.5" height="16.5" rx="2" />
            <path d="M11.75 18.5h2.5" />
          </>
        )}
      </svg>
      <span className={styles.glyphDot} />
    </span>
  );
}
