import type { Metadata } from "next";
import { GeistSans } from "geist/font/sans";
import { GeistMono } from "geist/font/mono";
import "./globals.css";
import { SiteHeader } from "@/components/SiteHeader";
import { loadRadarSnapshot } from "@/lib/snapshot";

export const metadata: Metadata = {
  title: {
    default: "Issue Radar | OpenFire",
    template: "%s | OpenFire",
  },
  description:
    "Pre-checked open-source contribution radar, PR watchtower, and portfolio sync powered by Rust + Next.js.",
};

const COLOR_SCHEME_SCRIPT = `
try {
  var saved = localStorage.getItem("color-scheme");
  var meta = document.querySelector('meta[name="color-scheme"]');
  if (meta && (saved === "light" || saved === "dark")) {
    meta.setAttribute("content", saved);
  }
} catch (e) {}
`.trim();

export default function RootLayout({
  children,
}: Readonly<{
  children: React.ReactNode;
}>) {
  const snapshot = loadRadarSnapshot();

  return (
    <html
      lang="en"
      className={`${GeistSans.variable} ${GeistMono.variable}`}
      suppressHydrationWarning
    >
      <head>
        <meta name="color-scheme" content="light dark" suppressHydrationWarning />
        <script dangerouslySetInnerHTML={{ __html: COLOR_SCHEME_SCRIPT }} />
      </head>
      <body className="flex min-h-screen flex-col bg-surface text-fg antialiased">
        <a
          href="#main-content"
          className="visually-hidden fixed left-4 top-4 z-50 rounded border border-fg bg-surface px-3 py-2 text-xs font-medium text-fg"
        >
          Skip to main content
        </a>
        <SiteHeader readyCount={snapshot.summary.readyCount} />
        <main id="main-content" tabIndex={-1} className="flex-1">
          {children}
        </main>
        <footer className="border-t border-subtle bg-surface">
          <div className="mx-auto flex max-w-6xl flex-wrap items-center justify-between gap-2 px-5 py-5 text-xs text-fg-muted sm:px-8">
            <p className="font-mono-tight">
              OpenFire · Rust Rule-4 Pre-Check Engine + Next.js
            </p>
            <p className="font-mono-tight tabular-nums">
              Zero database · Env-configured GitHub integration
            </p>
          </div>
        </footer>
      </body>
    </html>
  );
}
