// Devices — owned by area 4 (Devices, settings, host switcher): `devices/*`.
//
// Spec section 9: the orbit (THIS PC at the centre, one solid orbit ring and one dashed outer
// ring; a dart per paired device parked at a stable bearing with an upright glass tag; seen in
// the last five minutes: cobalt keel and a slow pulse; older: ink keel, still; revoked: grey,
// 55%, drifted outside the dashed ring, tag `REVOKED`; a pairing in progress: a ghost dart on a
// dashed trail from the rim, arriving and solidifying when accepted, turning away when rejected
// or expired), the left rail (tally PAIRED / SEEN TODAY, rows, `Revoke` → `Confirm` / `Cancel`,
// `Pair a device`), the boarding-pass code card and the citron `Pair this device?` card.
//
// Files: devices.tsx (the view and its state), orbit.tsx (the 3D object), rail.tsx, pass.tsx
// (the pass and the request card), model.ts (pure: freshness, bearings, labels, countdown,
// the ghost's phase).
// Reads: useDevices, usePairRequests, useStatus (tailscaleAddr), useConn (remote: pairing and
// revoking are `ON THAT PC ONLY`). Actions: startPairing, confirmPair, revokeDevice.
// Mock flags: `pair=code|request|expired`, `devices=many|none`, `tailscale=none|down`,
// `state=remote` (`pair.start` also raises a request after 4 s).

export type DevicesViewProps = Record<string, never>;
