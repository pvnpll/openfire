import type { Metadata } from "next";
import { WatchtowerView } from "@/components/WatchtowerView";
import { loadRadarSnapshot } from "@/lib/snapshot";

export const metadata: Metadata = {
  title: "PR Watchtower",
};

export default function PrsPage() {
  const snapshot = loadRadarSnapshot();
  return (
    <WatchtowerView
      prs={snapshot.watchtower}
      author={snapshot.author}
      generatedAt={snapshot.generatedAt}
    />
  );
}
