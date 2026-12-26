import { useEffect, type RefObject } from "react";

/** Up/down move between runs, R re-runs, L opens logs, / finds a repository, Esc goes back. */
export function useKeys(list: RefObject<HTMLElement | null>, onFind: () => void, onEscape: () => void, active: boolean) {
  useEffect(() => {
    // Behind a settings screen the keys belong to that screen.
    if (!active) return;
    function onKey(e: KeyboardEvent) {
      if (e.key === "Escape") return onEscape();
      const target = e.target as HTMLElement;
      // A run's tick box takes no typing, so the shortcuts stay.
      const typing = target.matches("input, textarea, select, [role=menuitem]") && !target.matches("li[data-run] input[type=checkbox]");
      if (e.ctrlKey || e.altKey || e.metaKey || typing) return;
      const rows = [...(list.current?.querySelectorAll<HTMLElement>("li[data-run]") ?? [])];
      const current = target.closest<HTMLElement>("li[data-run]");
      const index = current ? rows.indexOf(current) : -1;
      // With no rows to move between, the arrows keep scrolling.
      if ((e.key === "ArrowDown" || e.key === "ArrowUp") && rows.length) {
        e.preventDefault();
        rows[Math.max(0, Math.min(rows.length - 1, index + (e.key === "ArrowDown" ? 1 : -1)))]?.focus();
      } else if (e.key === "/") {
        e.preventDefault();
        onFind();
      } else if (current && ["r", "l"].includes(e.key.toLowerCase())) {
        const action = e.key.toLowerCase() === "r" ? "rerun" : "logs";
        current.querySelector<HTMLButtonElement>(`[data-a=${action}]`)?.click();
      }
    }
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [list, onFind, onEscape, active]);
}
