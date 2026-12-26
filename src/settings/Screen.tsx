import { useEffect, type ReactNode } from "react";

interface Props {
  title: string;
  onBack?: () => void;
  /** The screen's main button, kept in view while the content scrolls. */
  action?: ReactNode;
  children?: ReactNode;
}

/** Esc in one of these belongs to the control. */
const TYPING = "input:not([type=checkbox]):not([type=radio]), select, textarea, [role=menuitem]";

export function Screen({ title, onBack, action, children }: Props) {
  useEffect(() => {
    if (!onBack) return;
    const escape = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !(e.target as Element).matches?.(TYPING)) onBack();
    };
    document.addEventListener("keydown", escape);
    return () => document.removeEventListener("keydown", escape);
  }, [onBack]);

  return (
    <div className="screen">
      <header className="top">
        {onBack && <button className="btn" onClick={onBack}>Back</button>}
        <h1>{title}</h1>
        {action}
      </header>
      <div className="col">{children}</div>
    </div>
  );
}
