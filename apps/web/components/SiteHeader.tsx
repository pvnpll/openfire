"use client";

import Link from "next/link";
import { usePathname } from "next/navigation";
import { ThemeToggle } from "./ThemeToggle";

const NAV_ITEMS = [
  { href: "/", label: "Issue Radar" },
  { href: "/prs", label: "Watchtower" },
  { href: "/export", label: "Portfolio Export" },
  { href: "/inspect", label: "Live Pre-Check" },
];

export function SiteHeader({ readyCount }: { readyCount: number }) {
  const pathname = usePathname();

  return (
    <header className="border-b border-subtle bg-surface">
      <div className="mx-auto flex max-w-6xl flex-wrap items-center justify-between gap-4 px-5 py-4 sm:px-8">
        <div className="flex items-center gap-4">
          <Link
            href="/"
            className="inline-flex min-h-9 items-center gap-2.5 text-sm font-medium tracking-tight text-fg"
          >
            <span
              className="inline-flex h-5 w-5 items-center justify-center rounded border border-fg font-mono-tight text-[10px] font-semibold"
              aria-hidden="true"
            >
              OF
            </span>
            <span>OpenFire</span>
          </Link>
          <span className="hidden rounded-full border border-subtle px-2.5 py-0.5 font-mono-tight text-[11px] text-fg-muted sm:inline-block tabular-nums">
            {readyCount} ready
          </span>
        </div>

        <div className="flex items-center gap-2 sm:gap-3">
          <nav aria-label="Primary">
            <ul className="flex flex-wrap items-center gap-1 sm:gap-2">
              {NAV_ITEMS.map((item) => {
                const active =
                  item.href === "/"
                    ? pathname === "/"
                    : pathname.startsWith(item.href);
                return (
                  <li key={item.href}>
                    <Link
                      href={item.href}
                      aria-current={active ? "page" : undefined}
                      className={`inline-flex min-h-9 items-center rounded-md px-3 py-1.5 text-xs transition-colors ${
                        active
                          ? "bg-fg font-medium text-on-fg"
                          : "text-fg-muted hover:text-fg"
                      }`}
                    >
                      {item.label}
                    </Link>
                  </li>
                );
              })}
            </ul>
          </nav>
          <ThemeToggle />
        </div>
      </div>
    </header>
  );
}
