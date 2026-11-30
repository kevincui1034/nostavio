// Settings › one page's blocks, in order. One page is mounted at a time; each block is its own
// component in its own file, as before (the page only chooses which). What a page holds and the
// level of each row is `pages.ts`.

import type { SettingsPageId } from "../shell/router";
import { AgentPermsSection } from "./agent-perms";
import { AgentsSection } from "./agents";
import { AiUseSection } from "./ai-use";
import { AnswersForYouSection } from "./answers-for-you";
import { AutomationSection } from "./automation";
import { BoardsSection } from "./boards";
import { ImportRulesSection } from "./import-rules";
import { PortalsSection } from "./portals";
import { AssemblySection, MatchingRulesSection } from "./rules";
import {
  AboutSection,
  ChromeSection,
  ClaudeCodeSection,
  LookingForSection,
  MatchingSection,
  PacingSection,
  SubmissionSection,
  UsageSection,
  type Kit,
} from "./sections";
import { UpdatesSection } from "./updates";
import { WebViewSection } from "./web-view";

export function PageBody({ page, kit }: { page: SettingsPageId; kit: Kit }) {
  switch (page) {
    case "looking":
      return <LookingForSection {...kit} />;
    case "boards":
      return <BoardsSection />;
    case "matching":
      return (
        <>
          <MatchingSection {...kit} />
          {/* The rules behind ranking (debounced, rules.tsx). */}
          <MatchingRulesSection settings={kit.s} mark={kit.marks.rules} run={kit.run} />
        </>
      );
    case "resume":
      return <AssemblySection settings={kit.s} mark={kit.marks.assembly} run={kit.run} />;
    case "applying":
      return (
        <>
          <SubmissionSection {...kit} />
          {/* Round 7: shown while Answers is Automatic. */}
          <AnswersForYouSection {...kit} />
          <PacingSection {...kit} />
        </>
      );
    case "sites":
      return <PortalsSection />;
    case "importing":
      return <ImportRulesSection />;
    case "agents":
      return (
        <>
          <AgentsSection />
          <ClaudeCodeSection {...kit} />
        </>
      );
    case "ai-use":
      return (
        <>
          <AiUseSection />
          <UsageSection {...kit} />
        </>
      );
    case "automation":
      return <AutomationSection />;
    case "permissions":
      return <AgentPermsSection />;
    case "chrome":
      return <ChromeSection {...kit} />;
    case "web-view":
      return <WebViewSection {...kit} />;
    case "about":
      return (
        <>
          <AboutSection {...kit} />
          {/* This window's own installation, whatever host the window shows (updates.tsx). */}
          <UpdatesSection />
        </>
      );
  }
}
