import type { ReactNode } from "react";
import { useApi } from "../api";
import { ago, clock, repoLabel } from "../format";
import type { Costs, Figures, MinutesReport, Old, RunnerList, Trends } from "../types";
import { useShownData } from "./useShownData";

const RUNNERS_EVERY = 5 * 60_000;
const MINUTES_EVERY = 60 * 60_000;
/** As long as a history read is kept. */
const TRENDS_EVERY = 15 * 60_000;
/** While there is no connection, so that new figures follow soon after it returns. */
const OFFLINE_EVERY = 60_000;
const paced = (every: number) => (last: { offline: boolean } | null) => (last?.offline ? OFFLINE_EVERY : every);

interface Props {
  active: boolean;
  watched: string[];
  now: number;
  /** Counts the presses of Refresh. */
  asked: number;
}

/** Minutes, costs, runners and trends. Each is read on its own, so one failing leaves the others. */
export function Insights({ active, watched, now, asked }: Props) {
  const api = useApi();
  const repos = watched.join("\n");
  /** GitHub counts usage by the month in UTC. */
  const month = new Date(now).toISOString().slice(0, 7);
  const minutes = useShownData(api.listMinutes, active, `${month} ${asked}`, paced(MINUTES_EVERY));
  const runners = useShownData(api.listRunners, active, repos && `${asked}\n${repos}`, paced(RUNNERS_EVERY));
  const trends = useShownData(api.listTrends, active, repos && `${asked}\n${repos}`, paced(TRENDS_EVERY));
  const label = (repo: string) => repoLabel(repo, watched);

  return (
    <div className="insights">
      <Section title="Usage this month" what="the usage" {...minutes}>
        {(report) => <MinutesCards report={report} now={now} />}
      </Section>
      {/* A new month starts empty: last month's costs are not this month's. */}
      <CostSection key={month} active={active} asked={repos && `${asked}\n${repos}`} label={label} now={now} />
      <Section title="Runners" what="the runners" {...runners}>
        {(list) => <RunnerCards list={list} label={label} now={now} />}
      </Section>
      <Section title="Trends, last 30 days" what="the trends" {...trends}>
        {(found) => <TrendCards trends={found} label={label} now={now} />}
      </Section>
    </div>
  );
}

function Section<T>({ title, what, data, error, children }: { title: string; what: string; data: T | null; error: string | null; children: (data: T) => ReactNode }) {
  return (
    <section>
      <h2>{title}</h2>
      {error && <p className="banner" role="alert">Could not read {what}: {error}</p>}
      {data ? children(data) : !error && <p className="hint">Reading…</p>}
    </section>
  );
}

const count = (value: number) => value.toLocaleString("en-US");

const dollars = (cents: number) => `$${(cents / 100).toLocaleString("en-US", { minimumFractionDigits: 2, maximumFractionDigits: 2 })}`;

/** For something that did cost, however little. */
const price = (cents: number) => (cents === 0 ? "under $0.01" : dollars(cents));

function Used({ cents, included }: { cents: number; included: number }) {
  if (included === 0) return <strong>{dollars(cents)} used</strong>;
  return <strong className={cents >= included * 100 ? "over" : undefined}>{dollars(cents)} of ${count(included)}</strong>;
}

function MinutesCards({ report, now }: { report: MinutesReport; now: number }) {
  return (
    <>
      {report.accounts.map(({ name, minutes, from, forecastCents, problem }) => (
        <div className="card" key={name}>
          <div className="item">
            <span className="what">
              <b>{name}</b>
              {problem && <span>{from ? `From ${clock(from, now)}: ${problem}` : problem}</span>}
              {forecastCents !== null && <span>Heading for about {dollars(forecastCents)} of ${count(report.included)} this month</span>}
              {minutes && <span>{counted(minutes.total, "minute")}</span>}
              {minutes && minutes.byRepo.length > 0 && <span>{minutes.byRepo.map((s) => `${s.name} ${count(s.minutes)}`).join(" · ")}</span>}
              {minutes && minutes.byRunner.length > 0 && <span>{minutes.byRunner.map((s) => `${s.name} ${count(s.minutes)}`).join(" · ")}</span>}
              {minutes && minutes.billed > 0 && <span>${minutes.billed.toFixed(2)} billed</span>}
            </span>
            {minutes && <Used cents={minutes.usedCents} included={report.included} />}
          </div>
        </div>
      ))}
      <p className="hint">{report.accounts.some((a) => a.from) ? "" : `Read ${ago(report.readAt, now)}. `}Public repositories may be counted although they are free.</p>
    </>
  );
}

const counted = (value: number, one: string) => `${count(value)} ${one}${value === 1 ? "" : "s"}`;

function CostSection({ active, asked, label, now }: { active: boolean; asked: string; label: (repo: string) => string; now: number }) {
  const costs = useShownData(useApi().listCosts, active, asked, paced(TRENDS_EVERY));
  return (
    <Section title="Cost by workflow, this month" what="the costs" {...costs}>
      {(found) => <CostCards costs={found} label={label} now={now} />}
    </Section>
  );
}

function CostCards({ costs: { rows, again, uncounted, unpriced, partial, old, failed }, label, now }: { costs: Costs; label: (repo: string) => string; now: number }) {
  return (
    <>
      <OldNotes old={old} label={label} now={now} />
      {failed.map(({ repo, reason }) => <p className="banner" role="alert" key={repo}>{repo}: {reason}</p>)}
      <PartialNotes partial={partial} label={label} />
      {uncounted > 0 && <p className="hint">{counted(uncounted, "run")} {uncounted === 1 ? "is" : "are"} not counted yet.</p>}
      {unpriced && <p className="hint">No prices: {unpriced}</p>}
      {rows.length > 0 && (
        <div className="card">
          {rows.map(({ repo, workflow, runs, minutes, cents }) => (
            <div className="item" key={`${repo} ${workflow}`}>
              <span className="what"><b>{workflow}</b><span>{label(repo)} · {counted(runs, "run")} · {counted(minutes, "minute")}</span></span>
              {cents !== null && <strong>{price(cents)}</strong>}
            </div>
          ))}
        </div>
      )}
      {again.runs > 0 && (
        <p className="hint">Same code tested again: {counted(again.minutes, "minute")} in {counted(again.runs, "run")}{again.cents !== null && `, ${again.cents === 0 ? "" : "about "}${price(again.cents)}`}.</p>
      )}
      {rows.length > 0 && <p className="hint">Worked out from job times. GitHub bills only per repository.</p>}
      {rows.length === 0 && failed.length === 0 && uncounted === 0 && <p className="hint">Nothing used GitHub's machines this month.</p>}
    </>
  );
}

function PartialNotes({ partial, label }: { partial: { repo: string; from: string }[]; label: (repo: string) => string }) {
  return partial.map(({ repo, from }) => (
    <p className="hint" key={repo}>Only since {new Date(from).toLocaleDateString()} for {label(repo)}: it has more runs than can be read.</p>
  ));
}

/** One line for each reason, with the oldest time: a lost connection concerns every repository. */
function OldNotes({ old, label, now }: { old: Old[]; label: (repo: string) => string; now: number }) {
  return [...new Set(old.map((o) => o.reason))].map((reason) => {
    const those = old.filter((o) => o.reason === reason);
    const from = those.map((o) => o.from).reduce((a, b) => (Date.parse(a) < Date.parse(b) ? a : b));
    return <p className="hint" key={reason}>{those.map((o) => label(o.repo)).join(", ")}. From {clock(from, now)}: {reason}</p>;
  });
}

function RunnerCards({ list, label, now }: { list: RunnerList; label: (repo: string) => string; now: number }) {
  return (
    <>
      <OldNotes old={list.old} label={label} now={now} />
      {list.failed.map(({ repo, reason }) => <p className="banner" role="alert" key={repo}>{repo}: {reason}</p>)}
      {list.repos.map(({ repo, runners }) => (
        <div className="card" key={repo}>
          {runners.map((runner) => (
            <div className="item" key={runner.id}>
              <span className="what"><b>{runner.name}</b><span>{label(repo)} · {runner.os}</span></span>
              <strong className={runner.online ? "online" : "over"}>{!runner.online ? "Offline" : runner.busy ? "Busy" : "Idle"}</strong>
            </div>
          ))}
        </div>
      ))}
      {list.repos.length === 0 && list.failed.length === 0 && <p className="hint">No self-hosted runners in your watched repositories.</p>}
    </>
  );
}

function duration(secs: number): string {
  if (secs < 60) return `${secs} s`;
  if (secs < 3600) return `${Math.floor(secs / 60)} min${secs % 60 ? ` ${secs % 60} s` : ""}`;
  return `${Math.floor(secs / 3600)} h ${Math.floor((secs % 3600) / 60)} min`;
}

const summary = ({ failureRate, medianSecs }: Figures) =>
  [failureRate === null ? "no results" : `${failureRate}% failed`, medianSecs === null ? null : duration(medianSecs)].filter(Boolean).join(", ");

function TrendCards({ trends, label, now }: { trends: Trends; label: (repo: string) => string; now: number }) {
  return (
    <>
      <OldNotes old={trends.old} label={label} now={now} />
      {trends.failed.map(({ repo, reason }) => <p className="banner" role="alert" key={repo}>{repo}: {reason}</p>)}
      <PartialNotes partial={trends.partial} label={label} />
      {trends.rows.length > 0 && (
        <div className="card">
          {trends.rows.map((row) => (
            <div className="item" key={`${row.repo} ${row.workflow}`}>
              <span className="what">
                <b>{row.workflow}</b>
                <span>{label(row.repo)} · {counted(row.all.runs, "run")} · {summary(row.all)}</span>
                <span>
                  {row.recent.runs === 0 ? "No runs in the last 7 days" : `Last 7 days: ${summary(row.recent)}`}
                  {" · "}
                  {row.earlier.runs === 0 ? "nothing older to compare" : `before: ${summary(row.earlier)}`}
                </span>
              </span>
            </div>
          ))}
        </div>
      )}
      {trends.rows.length === 0 && trends.failed.length === 0 && <p className="hint">No runs in the last 30 days.</p>}
    </>
  );
}
