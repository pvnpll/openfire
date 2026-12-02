"use client";

import { useEffect, useState } from "react";

type Scheme = "light" | "dark";

function getSystemScheme(): Scheme {
  if (typeof window === "undefined" || !window.matchMedia) {
    return "light";
  }
  return window.matchMedia("(prefers-color-scheme: dark)").matches
    ? "dark"
    : "light";
}

function getEffectiveScheme(): Scheme {
  if (typeof document === "undefined") {
    return "light";
  }
  const meta = document.querySelector<HTMLMetaElement>(
    'meta[name="color-scheme"]'
  );
  const content = meta?.getAttribute("content");
  if (content === "dark" || content === "light") {
    return content;
  }
  return getSystemScheme();
}

function applyScheme(stored: Scheme | null) {
  const meta = document.querySelector<HTMLMetaElement>(
    'meta[name="color-scheme"]'
  );
  if (meta) {
    meta.setAttribute("content", stored ?? "light dark");
  }
}

export function ThemeToggle() {
  const [renderedScheme, setRenderedScheme] = useState<Scheme | null>(null);

  useEffect(() => {
    const sync = () => setRenderedScheme(getEffectiveScheme());
    sync();

    const media = window.matchMedia("(prefers-color-scheme: dark)");
    const onMediaChange = () => sync();
    const onStorage = (event: StorageEvent) => {
      if (event.key === "color-scheme") {
        const val =
          event.newValue === "light" || event.newValue === "dark"
            ? event.newValue
            : null;
        applyScheme(val);
        sync();
      }
    };

    media.addEventListener("change", onMediaChange);
    window.addEventListener("storage", onStorage);
    return () => {
      media.removeEventListener("change", onMediaChange);
      window.removeEventListener("storage", onStorage);
    };
  }, []);

  function handleToggle() {
    const current = getEffectiveScheme();
    const target: Scheme = current === "dark" ? "light" : "dark";
    const system = getSystemScheme();
    const nextStored: Scheme | null = target === system ? null : target;

    try {
      if (nextStored === null) {
        window.localStorage.removeItem("color-scheme");
      } else {
        window.localStorage.setItem("color-scheme", nextStored);
      }
    } catch {
      // Ignore storage failures in private browsing contexts
    }

    applyScheme(nextStored);
    setRenderedScheme(target);
  }

  const label =
    renderedScheme === "dark" ? "Switch to light theme" : "Switch to dark theme";

  return (
    <button
      type="button"
      onClick={handleToggle}
      aria-label={label}
      className="inline-flex min-h-9 min-w-9 items-center justify-center rounded-md border border-subtle px-2.5 py-1.5 text-xs font-mono-tight text-fg-muted transition-colors hover:border-fg hover:text-fg"
    >
      <span className="theme-toggle-light-icon items-center gap-1.5">
        <svg
          width="14"
          height="14"
          viewBox="0 0 24 24"
          fill="none"
          aria-hidden="true"
        >
          <circle
            cx="12"
            cy="12"
            r="4"
            stroke="currentColor"
            strokeWidth="1.75"
          />
          <path
            d="M12 2v2m0 16v2M4.93 4.93l1.41 1.41m11.32 11.32l1.41 1.41M2 12h2m16 0h2M4.93 19.07l1.41-1.41m11.32-11.32l1.41-1.41"
            stroke="currentColor"
            strokeWidth="1.75"
            strokeLinecap="round"
          />
        </svg>
        <span className="hidden sm:inline">Light</span>
      </span>
      <span className="theme-toggle-dark-icon items-center gap-1.5">
        <svg
          width="14"
          height="14"
          viewBox="0 0 24 24"
          fill="none"
          aria-hidden="true"
        >
          <path
            d="M21 12.79A9 9 0 1111.21 3 7 7 0 0021 12.79z"
            stroke="currentColor"
            strokeWidth="1.75"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
        </svg>
        <span className="hidden sm:inline">Dark</span>
      </span>
    </button>
  );
}
