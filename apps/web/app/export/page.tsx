import type { Metadata } from "next";
import { PortfolioExportView } from "@/components/PortfolioExportView";
import { loadRadarSnapshot } from "@/lib/snapshot";

export const metadata: Metadata = {
  title: "Portfolio Export",
};

export default function ExportPage() {
  const snapshot = loadRadarSnapshot();
  return (
    <PortfolioExportView
      items={snapshot.mergedExports}
      author={snapshot.author}
      generatedAt={snapshot.generatedAt}
    />
  );
}
