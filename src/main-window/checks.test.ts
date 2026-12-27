import { view } from "../test/fake";
import type { Run } from "../types";
import { checksOf } from "./checks";

const run = (more: Partial<Run>) => view({ headSha: "abc", ...more }).run;
const minutesAgo = (n: number) => new Date(Date.now() - n * 60_000).toISOString();
const of = (...runs: Run[]) => checksOf("abc", runs);

test("takes the latest run of each workflow", () => {
  expect(of(run({ conclusion: "failure", startedAt: minutesAgo(9) }), run({ startedAt: minutesAgo(1) }))).toBe("passed");
});
test("a failed push run is not hidden by a passed pull request run", () => {
  expect(of(run({ conclusion: "failure", event: "push", startedAt: minutesAgo(9) }), run({ event: "pull_request", startedAt: minutesAgo(1) }))).toBe("failed");
});
test("a failure outranks a running check", () => {
  const busy = run({ workflowId: 2, status: "inProgress", conclusion: null });
  expect(of(run({ conclusion: "timedOut" }), busy)).toBe("failed");
  expect(of(run({}), busy)).toBe("running");
});
test("only cancelled or skipped is none", () => {
  expect(of(run({ conclusion: "cancelled" }), run({ workflowId: 2, conclusion: "skipped" }))).toBe("none");
});
test("no run on this commit is none", () => {
  expect(of(run({ headSha: "old" }))).toBe("none");
});
test("a later skipped run does not hide a failed one", () => {
  expect(of(run({ conclusion: "failure", startedAt: minutesAgo(9) }), run({ conclusion: "skipped", startedAt: minutesAgo(1) }))).toBe("failed");
});
