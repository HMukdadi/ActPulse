import type { Status } from "./format";

const shapes = {
  failed: <><rect x="2" y="2" width="16" height="16" rx="3" fill="currentColor" /><path d="M7 7l6 6M13 7l-6 6" stroke="var(--solid-ink)" strokeWidth="1.8" strokeLinecap="round" /></>,
  running: <><circle cx="10" cy="10" r="7" fill="none" stroke="currentColor" strokeOpacity=".3" strokeWidth="2.2" /><path d="M10 3a7 7 0 0 1 7 7" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" /></>,
  passed: <><circle cx="10" cy="10" r="8" fill="currentColor" /><path d="M6.2 10.2l2.6 2.6 5-5.4" fill="none" stroke="var(--solid-ink)" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" /></>,
  other: <><circle cx="10" cy="10" r="7" fill="none" stroke="currentColor" strokeWidth="2" /><path d="M5.5 14.5l9-9" stroke="currentColor" strokeWidth="2" /></>,
};

/** Status is told by shape and color; `label` names it for screen readers. */
export function StatusIcon({ status, label }: { status: Status; label?: string }) {
  return (
    <svg className={`st ${status}`} viewBox="0 0 20 20" role={label ? "img" : undefined} aria-label={label} aria-hidden={label ? undefined : true}>
      {label && <title>{label}</title>}
      {shapes[status]}
    </svg>
  );
}

const glyphs = {
  menu: "M3 5h10M3 8h10M3 11h10",
  down: "M4.5 6.5L8 10l3.5-3.5",
  external: "M5.5 10.5l5-5M6 5.5h4.5V10",
  bell: "M4 11V7.2a4 4 0 0 1 8 0V11l1.2 1.4H2.8zM6.8 14.2h2.4",
  close: "M4.5 4.5l7 7M11.5 4.5l-7 7",
};

/** Decorative control icons, drawn in one stroke; the control carries the name. */
export function Icon({ name }: { name: keyof typeof glyphs }) {
  return (
    <svg className="ic" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
      <path d={glyphs[name]} />
    </svg>
  );
}
