import { afterEach, expect, it } from "vitest";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { fakeWatane, items, synced } from "../kit/watane_fake";
import { Console } from "./Console";
import { served } from "./served";

afterEach(cleanup);

const folder = "/home/alice/Notes";
const what = `workspace:${folder}`;
const tick = () => act(async () => { await new Promise((r) => setTimeout(r, 60)); }); // the view lists the kernel's profiles first (S40 r1)
const turn = (state: object) => JSON.stringify({ _meta: { watane: { type: "turn", state } } });
const chunk = (part: "message" | "thought", text: string, i?: number) => JSON.stringify({
  sessionUpdate: `agent_${part}_chunk`, content: { type: "text", text }, _meta: { watane: { at: 1000, i } },
});

// the consent wait in host 19.7's form (with the provider identity) and in the older one (the folder alone, S140 P1.3)
const current = `workspace:local/claude-code:${folder}`;
it.each([
  ["gone", "Connection to Claude Code ended", current],
  [`consent-refused(${current})`, `Workspace access was refused for ${folder}`, current],
  [`consent-refused(${what})`, `Workspace access was refused for ${folder}`, what],
])("ac1_ac2_shows_the_folder_wait_and_outcome_%s", async (cause, words, waiting) => {
  let started = false;
  const row = { id: "n1", title: "Notes session", profile: "scratch", backend: "claude", workspace: folder, updated: 1 };
  const host = fakeWatane({
    "sessions.profiles": () => ({ ok: [{ name: "scratch", backend: "claude", model: null }] }),
    "sessions.check": () => ({ ok: [] }),
    "sessions.list": () => ({ ok: started ? [row] : [] }),
    "sessions.start-in-folder": () => { started = true; return { ok: "n1" }; },
    "sessions.attach": () => ({ ok: "st1" }),
  });
  const page = render(<Console served={await served(host.w)} />);
  await tick();
  fireEvent.change(screen.getByRole("textbox", { name: "Folder path" }), { target: { value: folder } });
  fireEvent.change(screen.getByRole("textbox", { name: "Message" }), { target: { value: "Read my notes" } });
  fireEvent.click(screen.getByRole("button", { name: "Start session" }));
  await waitFor(() => expect(host.calls.some((call) => call.fn === "sessions.attach")).toBe(true));
  expect(host.calls.find((call) => call.fn === "sessions.start-in-folder")?.args).toEqual({
    key: expect.any(String), profile: "scratch", overlay: "{}", input: "Read my notes", folder,
  });
  expect(screen.getByTitle("Workspace")).toHaveTextContent(folder);
  const push = (...messages: [number, string][]) => act(() => host.push({ ...items(...messages), stream: "st1" }));
  push([1, synced(0)], [2, turn({ state: "running", since: 1, activity: { kind: "consent", what: waiting } })]);
  expect(await screen.findByText("Waiting for your answer in watane")).toBeInTheDocument();
  expect(document.querySelector(".wa-status-subject")?.textContent).toBe(` asking you whether this session may use ${folder}`);
  expect(screen.getByRole("status").textContent).toBe(`Waiting for your answer in watane asking you whether this session may use ${folder}`);
  push([3, turn({ state: "running", since: 1 })]);
  await waitFor(() => expect(screen.queryByText("Waiting for your answer in watane")).toBeNull());
  push([4, turn({ state: "idle", stop: { kind: "failed", error: "provider-ended", cause } })]);
  expect(await screen.findByText(`Failed: ${words}`)).toBeInTheDocument();
  page.unmount();
  render(<Console served={await served(host.w)} />);
  await tick();
  expect(screen.getByTitle("Workspace")).toHaveTextContent(folder);
});

it.each(["live text and thought", "an attach placeholder"])("ac1_discards_%s_when_the_provider_connection_ends", async (scenario) => {
  const host = fakeWatane({
    "sessions.list": () => ({ ok: [{ id: "n1", title: "Notes", profile: "scratch", backend: "claude", workspace: folder }] }),
    "sessions.attach": () => ({ ok: "st1" }),
  });
  render(<Console served={await served(host.w)} />);
  await waitFor(() => expect(host.calls.some((call) => call.fn === "sessions.attach")).toBe(true));
  let seq = 0;
  const push = (...messages: string[]) => act(() => host.push({ ...items(...messages.map((body): [number, string] => [++seq, body])), stream: "st1" }));
  const running = turn({ state: "running", since: 1 });
  if (scenario === "live text and thought") {
    push(synced(0), running, chunk("thought", "Finished thought"), chunk("message", "Finished message", 1));
  } else {
    const finished = JSON.stringify({ v: 1, i: 1, kind: "message", at: 1000, body: {
      role: "agent", content: [{ type: "text", text: "Finished message" }], thought: { text: "Finished thought", seconds: 0 },
    } });
    push(finished, JSON.stringify({ _meta: { watane: { type: "synced", through: 1, writing: true } } }), running);
  }
  fireEvent.click(await screen.findByRole("button", { name: "Thought for 0 s" }));
  expect(screen.getByText("Finished thought")).toBeVisible();
  if (scenario === "live text and thought") {
    push(chunk("thought", "Folded unfinished thought"), chunk("message", "Unfinished message"), chunk("thought", "Streaming unfinished thought"));
    expect(await screen.findByText("Streaming unfinished thought")).toBeVisible();
    expect(screen.getAllByRole("button", { name: "Thought for 0 s" })).toHaveLength(2);
    expect(screen.getByText("Unfinished message")).toBeVisible();
  } else {
    expect(screen.getByText("Writing…")).toBeVisible();
  }

  push(turn({ state: "idle", stop: { kind: "failed", error: "provider-ended", cause: "gone" } }));
  expect(await screen.findByText("Failed: Connection to Claude Code ended")).toBeVisible();
  expect(screen.getByText("Finished message")).toBeVisible();
  expect(screen.getByText("Finished thought")).toBeVisible();
  expect(screen.getAllByRole("button", { name: "Thought for 0 s" })).toHaveLength(1);
  expect(screen.queryByText("Unfinished message")).not.toBeInTheDocument();
  expect(screen.queryByText("Streaming unfinished thought")).not.toBeInTheDocument();
  expect(screen.queryByText("Writing…")).not.toBeInTheDocument();

  push(turn({ state: "running", since: 2 }), chunk("message", "Next live message"));
  expect(await screen.findByText("Next live message")).toBeVisible();
});

it("ac1_reports_a_failed_turn_in_words_and_moves_the_session_to_Recent", async () => {
  const host = fakeWatane({
    "sessions.list": () => ({ ok: [{ id: "n1", title: "Notes", profile: "scratch", backend: "claude", workspace: folder }] }),
    "sessions.attach": () => ({ ok: "st1" }),
  });
  const { container } = render(<Console served={await served(host.w)} />);
  await waitFor(() => expect(host.calls.some((call) => call.fn === "sessions.attach")).toBe(true));
  const group = () => container.querySelector('[aria-current="true"]')?.closest(".wa-group")?.querySelector(".wa-glabel");
  const push = (...messages: [number, string][]) => act(() => host.push({ ...items(...messages), stream: "st1" }));

  push([1, synced(0)], [2, turn({ state: "running", since: 1 })]);
  await waitFor(() => expect(group()).toHaveTextContent("Running"));
  push([3, turn({ state: "idle", stop: { kind: "failed", error: "provider-ended", cause: "failed: provider crashed" } })]);

  expect(await screen.findByText("Failed: Connection to Claude Code ended")).toBeVisible();
  expect(screen.queryByText(/provider crashed/)).toBeNull();
  expect(container.querySelector(".wa-footer")).toHaveTextContent("Turn failed · 0 tools");
  expect(group()).toHaveTextContent("Recent");
});

it("ac1_keeps_the_folder_and_message_when_the_host_rejects_the_path", async () => {
  const host = fakeWatane({
    "sessions.profiles": () => ({ ok: [{ name: "scratch", backend: "claude", model: null }] }),
    "sessions.check": () => ({ ok: [] }),
    "sessions.list": () => ({ ok: [] }),
    "sessions.start-in-folder": () => ({ err: { backend: "bad-launch: workspace: protected folder" } }),
  });
  render(<Console served={await served(host.w)} />);
  await tick();
  const path = screen.getByRole("textbox", { name: "Folder path" });
  const message = screen.getByRole("textbox", { name: "Message" });
  fireEvent.change(path, { target: { value: "/home/alice/.ssh" } });
  fireEvent.change(message, { target: { value: "Read" } });
  fireEvent.click(screen.getByRole("button", { name: "Start session" }));
  expect(await screen.findByRole("alert")).toHaveTextContent("protected folder");
  expect(path).toHaveValue("/home/alice/.ssh");
  expect(message).toHaveValue("Read");
  expect(host.calls.some((call) => call.fn === "sessions.attach")).toBe(false);
});

it.each([
  ["canonical path", { ok: [{ id: "n1", title: "Read", profile: "scratch", backend: "claude", workspace: folder, updated: 1 }] }, folder],
  ["typed path when list fails", { err: "busy" }, "/home/alice/link-to-notes"],
])("shows the %s after Start", async (_case, list, expected) => {
  const typed = "/home/alice/link-to-notes";
  let started = false;
  const host = fakeWatane({
    "sessions.profiles": () => ({ ok: [{ name: "scratch", backend: "claude", model: null }] }),
    "sessions.check": () => ({ ok: [] }),
    "sessions.list": () => started ? list : { ok: [] },
    "sessions.start-in-folder": () => { started = true; return { ok: "n1" }; },
    "sessions.attach": () => ({ ok: "st1" }),
    "sessions.read": () => ({ ok: { entries: [], last: 0 } }),
  });
  render(<Console served={await served(host.w)} />);
  await tick();
  fireEvent.change(screen.getByRole("textbox", { name: "Folder path" }), { target: { value: typed } });
  fireEvent.change(screen.getByRole("textbox", { name: "Message" }), { target: { value: "Read" } });
  fireEvent.click(screen.getByRole("button", { name: "Start session" }));
  expect(await screen.findByTitle("Workspace")).toHaveTextContent(expected);
});

async function openConsent(waiting: string, backend = "claude") {
  const host = fakeWatane({
    "sessions.list": () => ({ ok: [{ id: "n1", title: "Notes", profile: "scratch", backend, workspace: backend === "claude" ? folder : null }] }),
    "sessions.attach": () => ({ ok: "st1" }),
    "sessions.cancel": () => null,
    "sessions.interrupt": () => ({ ok: null }),
  });
  render(<Console served={await served(host.w)} />);
  await waitFor(() => expect(host.calls.some((call) => call.fn === "sessions.attach")).toBe(true));
  host.push({ ...items([1, synced(0)], [2, turn({ state: "running", since: 1, activity: { kind: "consent", what: waiting } })]), stream: "st1" });
  return () => host.calls.filter(({ fn }) => fn === "sessions.cancel" || fn === "sessions.interrupt");
}

it.each(["button", "Escape"])("ac1_stops_a_folder_consent_by_cancelling_the_provider_via_%s", async (control) => {
  const stops = await openConsent(current);
  await screen.findByText("Waiting for your answer in watane");
  expect(document.querySelector(".wa-status-subject")).toHaveTextContent(folder);
  if (control === "button") fireEvent.click(screen.getByRole("button", { name: "Stop" }));
  else fireEvent.keyDown(screen.getByRole("textbox", { name: "Message" }), { key: "Escape" });
  expect(stops()).toEqual([{ fn: "sessions.cancel", args: { session: "n1" } }]);
});

it("leaves_other_consent_stops_on_the_existing_interrupt_path", async () => {
  const stops = await openConsent("toolset:notes", "openai");
  await screen.findByText("Waiting for your answer in watane");
  fireEvent.click(screen.getByRole("button", { name: "Stop" }));
  expect(stops()).toEqual([{ fn: "sessions.interrupt", args: { session: "n1", replacement: null } }]);
});
