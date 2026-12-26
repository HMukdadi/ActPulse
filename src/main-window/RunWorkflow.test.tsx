import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach } from "vitest";
import { ApiContext } from "../api";
import { fakeApi, preferences, snapshot, view } from "../test/fake";
import type { Input, Startable } from "../types";
import { MainWindow } from "./MainWindow";

afterEach(cleanup);

const input = (name: string, more: Partial<Input> = {}): Input =>
  ({ name, description: "", required: false, default: "", kind: "text", options: [], ...more });
const startable = (inputs: Input[], more: Partial<Startable> = {}): Startable =>
  ({ workflows: [{ id: 5, name: "Deploy", inputs }], unreadable: [], environments: null, ...more });

async function open(answer: Startable = startable([])) {
  const fake = fakeApi(snapshot([view()]), preferences());
  fake.api.startable.mockResolvedValue(answer);
  await mount(fake);
  await click(/^app/);
  await click("Run workflow");
  return fake;
}
async function mount(fake: ReturnType<typeof fakeApi>) {
  render(<ApiContext.Provider value={fake.api}><MainWindow /></ApiContext.Provider>);
  await screen.findByRole("button", { name: "Refresh" });
  await act(async () => {});
}
const click = async (name: string | RegExp) => {
  await act(async () => fireEvent.click(screen.getByRole("button", { name })));
};
const set = async (label: string | RegExp, value: string) => {
  await act(async () => fireEvent.change(screen.getByLabelText(label), { target: { value } }));
};
const control = (label: string | RegExp) => screen.getByLabelText(label) as HTMLInputElement;
const run = () => screen.getByRole("button", { name: "Run" }) as HTMLButtonElement;

test("button_shows_only_when_one_repository_is_selected", async () => {
  await mount(fakeApi(snapshot([view()]), preferences()));
  expect(screen.queryByRole("button", { name: "Run workflow" })).toBeNull();
  await click(/^app/);
  expect(screen.getByRole("button", { name: "Run workflow" })).toBeTruthy();
});

test("default_branch_is_preselected_and_inputs_are_prefilled", async () => {
  const fake = await open(startable([input("version", { default: "1.2" })]));
  expect(control("Branch").value).toBe("main");
  expect(control("version").value).toBe("1.2");
  expect(fake.api.startable).toHaveBeenCalledWith("me/app", "main");
});

test("each_input_type_gets_its_control", async () => {
  await open(startable([
    input("n", { kind: "number" }), input("b", { kind: "boolean", default: "true" }),
    input("c", { kind: "choice", options: ["x", "y"] }), input("e", { kind: "environment" }),
  ]));
  expect(control("n").type).toBe("number");
  expect(control("b").checked).toBe(true);
  expect(control("c").tagName).toBe("SELECT");
  expect(control("e").tagName).toBe("INPUT");
  cleanup();
  await open(startable([input("e", { kind: "environment" })], { environments: ["prod"] }));
  expect(control("e").tagName).toBe("SELECT");
});

test("run_waits_for_required_answers", async () => {
  await open(startable([input("to", { kind: "choice", required: true, options: ["staging", "prod"] })]));
  expect(control(/^to/).value).toBe("");
  expect(run().disabled).toBe(true);
  await set(/^to/, "prod");
  expect(run().disabled).toBe(false);
});

test("sends_answers_as_text_and_omits_empty_optional_ones", async () => {
  const fake = await open(startable([input("note"), input("dry", { kind: "boolean" }), input("v", { default: "2" })]));
  await click("Run");
  expect(fake.api.startWorkflow).toHaveBeenCalledWith("me/app", 5, "main", [["dry", "false"], ["v", "2"]]);
  expect(screen.getByText("Requested: Deploy on me/app (main). It appears in the list shortly.")).toBeTruthy();
  expect(screen.queryByLabelText("Branch")).toBeNull();
});

test("an_older_branch_answer_is_ignored", async () => {
  const fake = fakeApi(snapshot([view()]), preferences());
  let slow: (s: Startable) => void = () => {};
  fake.api.startable.mockImplementation((_, branch) =>
    branch === "main" ? new Promise<Startable>((resolve) => { slow = resolve; }) : Promise.resolve(startable([input("new")])));
  await mount(fake);
  await click(/^app/);
  await click("Run workflow");
  await set("Branch", "dev");
  await act(async () => slow(startable([input("old")])));
  expect(screen.queryByLabelText("old")).toBeNull();
  expect(screen.getByLabelText("new")).toBeTruthy();
});

test("none_startable_says_so", async () => {
  await open(startable([], { workflows: [] }));
  expect(screen.getByText("No workflow on this branch can be started by hand.")).toBeTruthy();
});

test("an_unreadable_file_offers_github", async () => {
  const fake = await open(startable([], { workflows: [], unreadable: [{ name: "Broken", reason: "bad file", url: "u9" }] }));
  expect(screen.getByText(/bad file/)).toBeTruthy();
  await click("Open Broken on GitHub");
  expect(fake.api.openUrl).toHaveBeenCalledWith("u9");
});

test("a_refused_start_stays_on_the_form_with_the_reason", async () => {
  const fake = await open();
  fake.api.startWorkflow.mockRejectedValueOnce("GitHub refused: nope");
  await click("Run");
  expect(screen.getByRole("alert").textContent).toBe("GitHub refused: nope");
  expect(screen.getByLabelText("Branch")).toBeTruthy();
});

test("a_default_that_is_not_offered_is_never_sent_unseen", async () => {
  const fake = await open(startable([input("to", { kind: "environment", default: "production" })], { environments: ["Production-eu", "staging"] }));
  expect(control("to").value).toBe("");
  expect(run().disabled).toBe(true);
  await set("to", "staging");
  await click("Run");
  expect(fake.api.startWorkflow).toHaveBeenCalledWith("me/app", 5, "main", [["to", "staging"]]);
});

test("a_default_branch_beyond_the_listed_ones_is_still_shown", async () => {
  const fake = fakeApi(snapshot([view()]), preferences());
  fake.api.runTargets.mockResolvedValue({ default: "main", names: ["aaa"] });
  await mount(fake);
  await click(/^app/);
  await click("Run workflow");
  expect(control("Branch").value).toBe("main");
});

test("a_cleared_default_is_sent_as_empty", async () => {
  const fake = await open(startable([input("flags", { default: "--dry-run" })]));
  await set("flags", "");
  await click("Run");
  expect(fake.api.startWorkflow).toHaveBeenCalledWith("me/app", 5, "main", [["flags", ""]]);
});

test("no_environments_leaves_a_field_to_type_in", async () => {
  await open(startable([input("e", { kind: "environment", required: true })], { environments: [] }));
  expect(control(/^e/).tagName).toBe("INPUT");
});

test("a_late_answer_does_not_close_another_form", async () => {
  const fake = fakeApi(snapshot([view(), view({ repo: "me/api" })]), preferences({ watched: ["me/app", "me/api"] }));
  fake.api.startable.mockResolvedValue(startable([]));
  let refuse: (reason: string) => void = () => {};
  fake.api.startWorkflow.mockImplementationOnce(() => new Promise<void>((_, reject) => { refuse = reject; }));
  await mount(fake);
  await click(/^app/);
  await click("Run workflow");
  await click("Run");
  await click("Back");
  await click(/^api/);
  await click("Run workflow");
  await act(async () => refuse("GitHub refused: nope"));
  expect(screen.getByLabelText("Branch")).toBeTruthy();
  expect(screen.getByText("Deploy on me/app was not started: GitHub refused: nope")).toBeTruthy();
});
