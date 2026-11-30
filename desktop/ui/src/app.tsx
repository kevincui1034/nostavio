import { Shell } from "./shell/shell";
import { useRoute } from "./shell/router";
import { TakeoverView } from "./takeover/takeover";

/** The takeover window shows only its tab; every other route lives in the shell. */
export function App() {
  const route = useRoute();
  if (route.view === "takeover") return <TakeoverView appId={route.appId} />;
  return <Shell route={route} />;
}
