import { statusOf } from "../format";
import type { RunView } from "../types";
import { keyOf } from "./bulk";
import { RunRow } from "./RunRow";

interface Props {
  runs: RunView[];
  repos: string[];
  now: number;
  solo: boolean;
  onLogs: (view: RunView) => void;
  /** The page title, so a lone section does not repeat it. */
  title: string;
  /** Set in select mode. */
  selection?: { picked: Set<string>; toggle: (key: string) => void };
}

export function RunList({ runs, title, selection, ...row }: Props) {
  const isRunning = (v: RunView) => statusOf(v.run).kind === "running";
  const sections = [
    { title: "Needs you", runs: runs.filter((v) => v.needsYou) },
    { title: "In progress", runs: runs.filter((v) => !v.needsYou && isRunning(v)) },
    { title: "Recent", runs: runs.filter((v) => !v.needsYou && !isRunning(v)) },
  ].filter((s) => s.runs.length > 0);
  return (
    <>
      {sections.map((section) => (
        <section className="sec" key={section.title}>
          {(sections.length > 1 || section.title !== title) && <h2>{section.title}<span>{section.runs.length}</span></h2>}
          <ul>
            {section.runs.map((view) => (
              <RunRow
                key={keyOf(view)} view={view} {...row}
                select={selection && { checked: selection.picked.has(keyOf(view)), toggle: () => selection.toggle(keyOf(view)) }}
              />
            ))}
          </ul>
        </section>
      ))}
    </>
  );
}
