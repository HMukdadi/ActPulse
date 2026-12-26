import { statusOf } from "./format";
import { view } from "./test/fake";

test("says_when_a_run_waits_for_approval", () => {
  expect(statusOf(view({ status: "waiting", conclusion: null }).run)).toEqual({ kind: "running", name: "Waiting for approval" });
});
