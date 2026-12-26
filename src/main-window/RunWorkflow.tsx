import { useEffect, useRef, useState, type FormEvent } from "react";
import { useApi } from "../api";
import type { Branches, Input, Startable } from "../types";
import { useAction } from "./useAction";

interface Props {
  repo: string;
  onClose: () => void;
  /** What became of a request, to show on the list. */
  onStarted: (message: string) => void;
}

/** The list a control offers, or null for a free field. */
function choices(input: Input, environments: string[] | null): string[] | null {
  if (input.kind === "choice") return input.options;
  return input.kind === "environment" && environments?.length ? environments : null;
}

/** What a control shows before the user touches it. A required list with no default starts empty. */
function initial(input: Input): string {
  if (input.default) return input.default;
  if (input.kind === "boolean") return "false";
  return input.kind === "choice" && !input.required ? input.options[0] ?? "" : "";
}

export function RunWorkflow({ repo, onClose, onStarted }: Props) {
  const api = useApi();
  const [targets, setTargets] = useState<Branches | null>(null);
  const [branch, setBranch] = useState("");
  const [data, setData] = useState<Startable | null>(null);
  const [chosen, setChosen] = useState<number | null>(null);
  const [answers, setAnswers] = useState<Record<string, string>>({});
  const [loadError, setLoadError] = useState("");
  const start = useAction();

  useEffect(() => {
    let wanted = true;
    api.runTargets(repo).then(
      (found) => { if (wanted) { setTargets(found); setBranch(found.default); } },
      (reason) => { if (wanted) setLoadError(String(reason)); },
    );
    return () => { wanted = false; };
  }, [api, repo]);

  useEffect(() => {
    if (!branch) return;
    let wanted = true;
    setData(null);
    setLoadError("");
    setAnswers({});
    api.startable(repo, branch).then(
      (found) => { if (wanted) { setData(found); setChosen(found.workflows[0]?.id ?? null); } },
      (reason) => { if (wanted) setLoadError(String(reason)); },
    );
    return () => { wanted = false; };
  }, [api, repo, branch]);

  const workflow = data?.workflows.find((w) => w.id === chosen);
  const offered = (input: Input) => choices(input, data?.environments ?? null);
  // A list can only show what it offers, so anything else counts as not chosen yet.
  const value = (input: Input) => {
    const wanted = answers[input.name] ?? initial(input);
    const options = offered(input);
    return options && !options.includes(wanted) ? "" : wanted;
  };
  // A default the list cannot show must be chosen, or GitHub would use it unseen.
  const missing = (i: Input) =>
    value(i) === "" && (i.required || (answers[i.name] === undefined && i.default !== "" && offered(i) !== null));
  const unanswered = workflow?.inputs.some(missing) ?? true;

  const open = useRef(true);
  useEffect(() => {
    open.current = true;
    return () => { open.current = false; };
  }, []);

  function submit(event: FormEvent) {
    event.preventDefault();
    if (!workflow) return;
    const sent = workflow.inputs.map((i): [string, string] => [i.name, value(i)])
      // GitHub fills in the default for anything left out, so a cleared one is sent empty.
      .filter(([name, v]) => v !== "" || workflow.inputs.some((i) => i.name === name && i.default !== ""));
    void start.act(async () => {
      try {
        await api.startWorkflow(repo, workflow.id, branch, sent);
      } catch (reason) {
        if (open.current) throw reason;
        onStarted(`${workflow.name} on ${repo} was not started: ${String(reason)}`);
        return;
      }
      onStarted(`Requested: ${workflow.name} on ${repo} (${branch}). It appears in the list shortly.`);
      if (open.current) onClose();
    });
  }

  return (
    <section className="log" aria-label="Run a workflow">
      <div className="head">
        <button className="btn" autoFocus onClick={onClose}>Back</button>
        <h2>Run a workflow <span>{repo}</span></h2>
      </div>
      <div className="runform">
        {loadError && <p className="note err" role="alert">{loadError}</p>}
        {targets && (
          <label className="token">
            Branch
            <select value={branch} onChange={(e) => setBranch(e.target.value)}>
              {(targets.names.includes(targets.default) ? targets.names : [targets.default, ...targets.names]).map((name) => <option key={name}>{name}</option>)}
            </select>
          </label>
        )}
        {!data && !loadError && <p className="hint">Loading workflows…</p>}
        {data && data.workflows.length === 0 && <p className="hint">No workflow on this branch can be started by hand.</p>}
        {data && workflow && (
          <form onSubmit={submit}>
            <label className="token">
              Workflow
              <select value={workflow.id} onChange={(e) => { setChosen(Number(e.target.value)); setAnswers({}); }}>
                {data.workflows.map((w) => <option key={w.id} value={w.id}>{w.name}</option>)}
              </select>
            </label>
            {workflow.inputs.map((input) => (
              <Field
                key={input.name} input={input} value={value(input)} options={offered(input)}
                onChange={(next) => setAnswers((all) => ({ ...all, [input.name]: next }))}
              />
            ))}
            {start.error && <p className="note err" role="alert">{start.error}</p>}
            <button className="btn solid" disabled={start.busy || unanswered}>Run</button>
          </form>
        )}
        {data?.unreadable.map((broken) => (
          <p className="note err" key={broken.url}>
            {broken.name}: {broken.reason}{" "}
            <button type="button" className="link" aria-label={`Open ${broken.name} on GitHub`} onClick={() => void api.openUrl(broken.url)}>Open on GitHub</button>
          </p>
        ))}
      </div>
    </section>
  );
}

interface FieldProps {
  input: Input;
  value: string;
  options: string[] | null;
  onChange: (value: string) => void;
}

function Field({ input, value, options, onChange }: FieldProps) {
  const label = input.required ? `${input.name} (required)` : input.name;
  const hint = input.description && <span className="hint">{input.description}</span>;
  if (input.kind === "boolean") {
    return (
      <label className="check">
        <input type="checkbox" aria-label={label} checked={value === "true"} onChange={(e) => onChange(String(e.target.checked))} />
        <span>{label}{hint}</span>
      </label>
    );
  }
  return (
    <label className="token">
      {label}
      {options ? (
        <select aria-label={label} value={value} onChange={(e) => onChange(e.target.value)}>
          {(value === "" || (input.kind === "environment" && !input.required)) && <option value="">Choose…</option>}
          {options.map((option) => <option key={option}>{option}</option>)}
        </select>
      ) : (
        <input aria-label={label} type={input.kind === "number" ? "number" : "text"} value={value} onChange={(e) => onChange(e.target.value)} />
      )}
      {hint}
    </label>
  );
}
