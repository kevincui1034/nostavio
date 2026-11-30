// Bank › YOU (round 5, `plans/nostavio-import-simplify.md` §6): Profile and Forms on one sheet,
// one home per fact (you.logic.ts `YOU_GROUPS`): CONTACT · EDUCATION · STANDING ANSWERS ·
// WHERE · HOW YOU HEARD · ADDRESS · LANGUAGES · PAY · START · PERMITS · CITIZENSHIP · RATINGS ·
// PAST EMPLOYERS. The head counts what is not set across all of them; each section keeps its
// own save mark (a value edited in place shows its own). An empty fact reads `NOT SET`, never a
// guess. Click a value to edit; Enter saves, Escape cancels. Nothing here is a host-path action:
// it works the same on another PC.

import { updateBank } from "../host/actions";
import type { ApplicationProfile, Identity, WorkspaceView } from "../host/gen";
import {
  AddressSection,
  CitizenshipSection,
  DEVICES,
  LanguagesSection,
  OrderSection,
  PaySection,
  PermitsSection,
  RatingsSection,
  Row,
  Section,
  StandingSection,
  StartSection,
  Unset,
  WorkedSection,
  type SaveIdentity,
  type SaveProfile,
} from "./forms";
import { OrderChips, Pills } from "./forms-parts";
import { legacyOf, legacyRatings } from "./forms.logic";
import { EditText, Mono, SheetHead, useSaved } from "./parts";
import { CONTACT_FIELDS, GROUP_TITLE, ONE_LINE, SCHOOL_FIELDS, schoolsOf, withSchool, youUnset } from "./you.logic";
import styles from "./forms.module.css";

export function YouSheet({ view }: { view: WorkspaceView }) {
  const { identity, profile } = view;
  const saveIdentity: SaveIdentity = (patch) => updateBank({ kind: "identity", identity: { ...identity, ...patch } });
  const saveProfile: SaveProfile = (patch) => updateBank({ kind: "profile", profile: { ...profile, ...patch } });
  const unset = youUnset(view);
  const legacy = legacyOf(profile);

  return (
    <div className={styles.sheet}>
      <SheetHead label="YOU">
        <Mono tone="muted">{unset > 0 ? `${unset} NOT SET` : "ALL SET"}</Mono>
      </SheetHead>

      <ContactSection identity={identity} save={saveIdentity} />
      <EducationSection identity={identity} save={saveIdentity} />
      <StandingSection legal={profile.legal} save={saveProfile} lead={<OneLineRows profile={profile} save={saveProfile} />} />
      <OrderSection title={GROUP_TITLE.where} rowLabel="IN ORDER" items={profile.locationOrder} placeholder="Add a place" onChange={(locationOrder) => saveProfile({ locationOrder })} />
      <OrderSection
        title={GROUP_TITLE.heard}
        rowLabel="IN ORDER"
        items={profile.hearAboutOrder}
        placeholder="Add an answer"
        legacy={legacy.heard}
        saveLegacy={saveProfile}
        onChange={(hearAboutOrder) => saveProfile({ hearAboutOrder })}
      />
      <AddressSection address={identity.address} save={saveIdentity} />
      <LanguagesSection languages={identity.languages} save={saveIdentity} />
      <PaySection profile={profile} legacy={legacy.pay} save={saveProfile} />
      <StartSection rule={profile.startRule} legacy={legacy.start} save={saveProfile} />
      <PermitsSection profile={profile} save={saveProfile} />
      <CitizenshipSection profile={profile} save={saveProfile} />
      <RatingsSection rule={profile.ratingRule} legacy={legacyRatings(profile)} save={saveProfile} />
      <WorkedSection profile={profile} save={saveProfile} />
    </div>
  );
}

/** Name, contact, links, place, the one-line introduction, and the phone's type. */
function ContactSection({ identity, save }: { identity: Identity; save: SaveIdentity }) {
  const saver = useSaved();
  const row = ({ field, label, multiline }: (typeof CONTACT_FIELDS)[number]) => (
    <Row key={field} label={label}>
      <EditText value={identity[field]} label={`Edit ${label.toLowerCase()}`} multiline={multiline} onSave={(v) => save({ [field]: v })} />
    </Row>
  );
  const [name, email, phone, ...rest] = CONTACT_FIELDS;
  return (
    <Section title={GROUP_TITLE.contact} saver={saver}>
      {[name, email, phone].map(row)}
      <Row label="PHONE TYPE" wide>
        <span className={styles.line}>
          <Pills label="Phone type" value={identity.phoneDevice ?? undefined} options={DEVICES} onPick={(v) => void saver.run(() => save({ phoneDevice: v }))} />
          {identity.phoneDevice === null && <Unset />}
        </span>
      </Row>
      {rest.map(row)}
    </Section>
  );
}

/** Each school: name, degree, years, then the order its fields of study are offered, its country. */
function EducationSection({ identity, save }: { identity: Identity; save: SaveIdentity }) {
  const saver = useSaved();
  const schools = schoolsOf(identity);
  const saveSchool = (i: number, patch: Parameters<typeof withSchool>[2]) => save({ education: withSchool(identity, i, patch) });
  return (
    <Section title={GROUP_TITLE.education} saver={saver} aside={schools.length > 1 ? <Mono tone="muted">{schools.length} SCHOOLS</Mono> : undefined}>
      {schools.map((school, i) => {
        const n = schools.length > 1 ? ` ${i + 1}` : "";
        const held = identity.education.length > 0;
        return (
          <div key={i} className={styles.block}>
            {SCHOOL_FIELDS.map(({ field, label }) => (
              <Row key={field} label={`${label}${n}`}>
                <EditText value={school[field]} label={`Edit ${label.toLowerCase()}${n}`} onSave={(v) => saveSchool(i, { [field]: v })} />
              </Row>
            ))}
            {held && (
              <>
                <Row label="FIELD ORDER" wide>
                  <OrderChips
                    label={`Field of study at ${school.school || "school"}`}
                    items={school.fieldOfStudy}
                    placeholder="Add a field"
                    onChange={(fieldOfStudy) => void saver.run(() => saveSchool(i, { fieldOfStudy }))}
                  />
                </Row>
                <Row label="COUNTRY">
                  <EditText value={school.country} label={`Edit the country of ${school.school || "the school"}`} onSave={(country) => saveSchool(i, { country })} />
                </Row>
              </>
            )}
          </div>
        );
      })}
    </Section>
  );
}

/** The one-line answers forms ask (work authorisation, clearance, …), at the top of STANDING ANSWERS. */
function OneLineRows({ profile, save }: { profile: ApplicationProfile; save: SaveProfile }) {
  return (
    <>
      {ONE_LINE.map(({ field, label }) => (
        <Row key={field} label={label}>
          <EditText value={profile[field]} label={`Edit ${label.toLowerCase()}`} onSave={(v) => save({ [field]: v })} />
        </Row>
      ))}
    </>
  );
}
