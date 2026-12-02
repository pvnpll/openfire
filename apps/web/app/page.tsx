import { IssueRadarView } from "@/components/IssueRadarView";
import { loadRadarSnapshot } from "@/lib/snapshot";

export default function HomePage() {
  const snapshot = loadRadarSnapshot();
  return <IssueRadarView snapshot={snapshot} />;
}
