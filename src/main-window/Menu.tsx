import { useEffect, useRef, useState, type ReactNode } from "react";

export interface MenuItem {
  title: string;
  detail?: string;
  run: () => void;
}

/** A button with a small drop-down; closes on choice, Escape or an outside click. */
export function Menu({ label, children, items }: { label: string; children: ReactNode; items: MenuItem[] }) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLSpanElement>(null);

  useEffect(() => {
    if (!open) return;
    root.current?.querySelector<HTMLButtonElement>("[role=menuitem]")?.focus();
    const outside = (e: MouseEvent) => { if (!root.current?.contains(e.target as Node)) setOpen(false); };
    const escape = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      setOpen(false);
      root.current?.querySelector<HTMLButtonElement>("[aria-haspopup]")?.focus();
    };
    document.addEventListener("click", outside);
    document.addEventListener("keydown", escape);
    return () => {
      document.removeEventListener("click", outside);
      document.removeEventListener("keydown", escape);
    };
  }, [open]);

  return (
    <span className="menu" ref={root}>
      <button className="btn" aria-label={label} aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen(!open)}>
        {children}
      </button>
      {open && (
        <div className="pop" role="menu">
          {items.map((item) => (
            <button role="menuitem" key={item.title} onClick={() => { setOpen(false); item.run(); }}>
              <strong>{item.title}</strong>
              {item.detail && <span>{item.detail}</span>}
            </button>
          ))}
        </div>
      )}
    </span>
  );
}
