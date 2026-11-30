// The need cards — owned by area 2 (Dossier): `deck/needs/*`.
//
// Spec section 7: one citron card per open need, newest first, each its own shape: Question,
// ApproveVersion, ApproveSubmit, SubmitYourself, Captcha, SignIn, SystemDialog, Budget, Consent,
// and `Check it` (an uncertain submission: `app.check`, no host need). The dossier's left column
// renders `<NeedStack>` in place of the website's single blocker card.
//
// - Primary: one card's main action is the ink pill with the cobalt arrow: `Approve and submit`
//   when present, else the newest card's. `Check it` is never the nudge (two equal buttons).
// - A need that leaves `app.needs` (answered here, in the Answers sheet, or by the host) plays
//   the check morph, then collapses. A refused action shakes the card once and shows one mono
//   line (`failLine`).
// - Actions: answerNeed(appId, needId, value, remember) for Question (`Remember` on by default);
//   "continue" | "stop" for Budget; "agree" | "skip" for Consent · approveSubmit(appId) ·
//   takeOver(appId, company) for Captcha, SignIn, SubmitYourself · reconcile(appId, submitted)
//   for Check it. ApproveVersion's `Review` turns the pile to Résumé (approving is the sheet's).
// - A question's typed text and its `Remember` live in `drafts.ts`, shared with its Answers row.
//
// Mock flags: `?needs=question,options,approve-version,approve-submit,captcha,sign-in,
// submit-yourself,system-dialog,budget,consent,consent-required,uncertain` puts them on Fernway
// (newest last); `fail=needs` makes the actions fail.

import type { Need } from "../../host/gen";
import type { DeckApp, SheetId } from "../model";

export type NeedStackProps = {
  app: DeckApp;
  /** Bring a sheet forward (`Review` → Résumé). */
  onSheet: (sheet: SheetId) => void;
  /** The last card finished its exit while it held focus: put focus somewhere sensible. */
  onSettled: () => void;
};

/** One entry of the stack: a host need, or `Check it` (`need: null`). */
export type NeedItem = { id: string; need: Need | null; created: string };

export type NeedCardProps = {
  app: DeckApp;
  item: NeedItem;
  /** This card carries the single primary action. */
  primary: boolean;
  /** The need has left the application: play the check morph and collapse. */
  leaving: boolean;
  /** The collapse finished (`hadFocus`: focus was inside the card). */
  onGone: (id: string, hadFocus: boolean) => void;
  onSheet: (sheet: SheetId) => void;
  /** The résumé file the form receives (`RESUME` on Ready to send). */
  resumeFile: string;
  /** Tokens allowed per application (`Budget`), when set. */
  budget: number | null;
};
