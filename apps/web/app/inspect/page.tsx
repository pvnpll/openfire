import type { Metadata } from "next";
import { LivePreCheckView } from "@/components/LivePreCheckView";

export const metadata: Metadata = {
  title: "Live Issue Pre-Check",
};

export default async function InspectPage({
  searchParams,
}: {
  searchParams: Promise<{ url?: string }>;
}) {
  const { url } = await searchParams;
  return <LivePreCheckView initialUrl={url ?? ""} />;
}
