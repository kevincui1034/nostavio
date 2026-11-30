// Devices: the orbit (design spec section 9). The manifest's rail at left (tally, one row per
// device, `Pair a device`), the orbit filling the stage, and over it the pairing pass or a
// citron `Pair this device?` request (which outranks the pass). On a remote PC pairing and
// revoking are `ON THAT PC ONLY`.

import { useEffect, useMemo, useRef, useState } from "react";
import { confirmPair, revokeDevice, startPairing } from "../host/actions";
import { flag } from "../host/boot";
import type { Device, PairCode } from "../host/gen";
import { useConn, useDevices, usePairRequests, useStatus } from "../host/store";
import { nowMs, useNow } from "../host/time";
import { asHostError } from "../host/transport";
import type { DevicesViewProps } from "./contracts";
import {
  GHOST_EXIT_MS,
  addressLabel,
  countdown,
  deviceBearings,
  freshness,
  ghostBearing,
  ghostPhase,
  isTailscaleMissing,
  seenToday,
  type PairOutcome,
} from "./model";
import { Orbit, type OrbitDart } from "./orbit";
import { PairPass, RequestCard } from "./pass";
import { Rail } from "./rail";
import styles from "./devices.module.css";

type Shown = { code: PairCode | null; issued: number; missing: boolean };

/** Fresh first, then by last seen; revoked last. */
function railOrder(list: Device[]): Device[] {
  return [...list].sort((a, b) => {
    if (a.revoked !== b.revoked) return a.revoked ? 1 : -1;
    const sa = a.lastSeen ?? "";
    const sb = b.lastSeen ?? "";
    if (sa !== sb) return sa < sb ? 1 : -1;
    return a.pairedAt < b.pairedAt ? 1 : -1;
  });
}

export function DevicesView(_: DevicesViewProps) {
  const devices = useDevices();
  const requests = usePairRequests();
  const status = useStatus();
  const { host } = useConn();
  const remote = host.kind === "remote";

  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [hoverId, setHoverId] = useState<string | null>(null);
  const [shown, setShown] = useState<Shown | null>(null);
  const [pairing, setPairing] = useState(false);
  const [pairError, setPairError] = useState<string | null>(null);
  const [outcome, setOutcome] = useState<PairOutcome | null>(null);
  const [expiredFor, setExpiredFor] = useState<string | null>(null);
  const [answering, setAnswering] = useState(false);
  const [answerError, setAnswerError] = useState<string | null>(null);
  const [baseline, setBaseline] = useState<ReadonlySet<string> | null>(null);
  const railRef = useRef<HTMLDivElement>(null);

  const now = useNow(shown ? 1000 : 15_000);
  const list = useMemo(() => (devices.status === "ready" ? devices.value : []), [devices]);

  // Devices present when the view first had data never play the arrival crossfade.
  if (baseline === null && devices.status === "ready") setBaseline(new Set(list.map((d) => d.id)));

  const left = shown?.code ? countdown(shown.code.expires, shown.issued, now) : null;
  const codeLive = !!left && !left.expired;
  // The code ran out while shown: the ghost turns away (once per code).
  if (shown?.code && left?.expired && expiredFor !== shown.code.expires) {
    setExpiredFor(shown.code.expires);
    if (requests.length === 0) setOutcome({ kind: "expired", at: nowMs() });
  }

  useEffect(() => {
    if (!outcome) return;
    const timer = window.setTimeout(() => setOutcome(null), GHOST_EXIT_MS);
    return () => window.clearTimeout(timer);
  }, [outcome]);

  const open = async () => {
    setPairing(true);
    setPairError(null);
    try {
      const code = await startPairing();
      setShown({ code, issued: nowMs(), missing: false });
    } catch (e) {
      const err = asHostError(e);
      if (isTailscaleMissing(err.message)) setShown({ code: null, issued: nowMs(), missing: true });
      else setPairError(err.code === "forbidden" ? "ON THAT PC ONLY" : err.message);
    } finally {
      setPairing(false);
    }
  };

  // Demo: `pair=code` (and `pair=expired`) open on a code.
  useEffect(() => {
    const f = flag("pair");
    if (f !== "code" && f !== "expired") return;
    const timer = window.setTimeout(() => void open(), 0);
    return () => window.clearTimeout(timer);
  }, []);

  const close = () => {
    setShown(null);
    requestAnimationFrame(() => railRef.current?.querySelector<HTMLButtonElement>("[data-pair]")?.focus());
  };

  const answer = async (accept: boolean) => {
    const req = requests[0];
    if (!req) return;
    setAnswering(true);
    setAnswerError(null);
    // Set before the request drops, so the ghost goes straight from approaching to arriving
    // (or leaving) without unmounting in between.
    setOutcome({ kind: accept ? "accepted" : "rejected", at: nowMs() });
    try {
      await confirmPair(req.pairingId, accept);
      // The code is spent either way.
      setShown(null);
    } catch (e) {
      setOutcome(null);
      setAnswerError(asHostError(e).message);
    } finally {
      setAnswering(false);
    }
  };

  const revoke = async (id: string) => {
    try {
      await revokeDevice(id);
    } catch (e) {
      throw new Error(asHostError(e).message);
    }
  };

  const bearings = useMemo(() => deviceBearings(list), [list]);
  const darts: OrbitDart[] = list.map((d) => ({
    id: d.id,
    name: d.name,
    kind: d.kind,
    bearing: bearings[d.id] ?? 0,
    freshness: freshness(d, now),
    arrived: baseline !== null && !baseline.has(d.id),
  }));
  const paired = list.filter((d) => !d.revoked).length;
  const today = list.filter((d) => seenToday(d, now)).length;

  const phase = ghostPhase({ codeLive, requested: requests.length > 0, outcome, now: outcome ? outcome.at : now });
  // The ghost aims where the next device will park; once it has arrived, the device holds that bearing.
  const ghostAt = useMemo(() => {
    const before = outcome?.kind === "accepted" ? list.filter((d) => baseline?.has(d.id) ?? true) : list;
    return ghostBearing(before);
  }, [list, outcome, baseline]);

  const st = status.status === "ready" ? status.value : null;
  const address = addressLabel(st?.tailscaleAddr ?? null, shown?.missing ?? false);
  const padLabel = list.length === 0 ? "NO DEVICES" : remote ? host.name.toUpperCase() : "THIS PC";
  const request = requests[0];

  return (
    <div className={styles.root}>
      <div ref={railRef} className={styles.rail}>
        <Rail
          devices={railOrder(list)}
          now={now}
          loading={devices.status === "loading"}
          error={devices.status === "failed" ? devices.error : null}
          paired={paired}
          seenToday={today}
          selectedId={selectedId}
          remote={remote}
          pairing={pairing}
          pairError={pairError}
          onSelect={setSelectedId}
          onHover={setHoverId}
          onRevoke={revoke}
          onPair={() => void open()}
        />
      </div>

      <div className={styles.stage}>
        <Orbit
          darts={darts}
          padLabel={padLabel}
          paired={paired}
          ghost={{ phase, bearing: ghostAt }}
          activeId={hoverId ?? selectedId}
          selectedId={selectedId}
          onHover={setHoverId}
          onSelect={(id) => setSelectedId((cur) => (cur === id ? null : id))}
        />

        {(request || shown) && (
          <div className={styles.cards}>
            {request ? (
              <RequestCard
                key={request.pairingId}
                name={request.deviceName}
                kind={request.kind}
                more={requests.length - 1}
                busy={answering}
                error={answerError}
                onAnswer={(accept) => void answer(accept)}
              />
            ) : shown ? (
              <PairPass
                key={shown.code?.expires ?? "none"}
                code={shown.code}
                issued={shown.issued}
                now={now}
                address={address}
                busy={pairing}
                onNewCode={() => void open()}
                onDone={close}
              />
            ) : null}
          </div>
        )}
      </div>
    </div>
  );
}
