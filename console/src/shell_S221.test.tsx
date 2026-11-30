// S221-3: a session on a shell profile looks like any other on the console. A start that watane's
// shell start refuses (S220's bad-launch) shows its cause with the message kept; a Bash tool call
// streams as a tool row with its command (TECHNICAL 18.6, 9.8).
import { afterEach, expect, it } from "vitest";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { fakeWatane, items, synced } from "../kit/watane_fake";
import { Console } from "./Console";
import { served } from "./served";

afterEach(cleanup);

const tick = () => act(async () => { await new Promise((r) => setTimeout(r, 60)); });
const shell = { name: "shell", backend: "claude", model: null };
const update = (u: object, i: number) => JSON.stringify({ ...u, _meta: { watane: { at: 1000, i } } });

it.each([
  ["bad-launch: sandbox: use plain domain names", "sandbox: use plain domain names"],
  ["bad-launch: workspace: a shell workspace path cannot contain a sandbox glob character", "a shell workspace path cannot contain a sandbox glob character"],
  ["bad-launch: input: not-yours", "input: not-yours"],
])("ac1_a_shell_start_the_host_refuses_shows_its_cause_%s", async (backend, cause) => {
  const host = fakeWatane({
    "sessions.profiles": () => ({ ok: [shell] }),
    "sessions.check": () => ({ ok: [] }),
    "sessions.list": () => ({ ok: [] }),
    "sessions.start": () => ({ err: { backend } }),
  });
  render(<Console served={await served(host.w)} />);
  await tick();
  const message = screen.getByRole("textbox", { name: "Message" });
  fireEvent.change(message, { target: { value: "run the tests" } });
  fireEvent.click(screen.getByRole("button", { name: "Start session" }));
  expect(await screen.findByRole("alert")).toHaveTextContent(`The kernel could not do that: ${backend}`);
  expect(screen.getByRole("alert")).toHaveTextContent(cause);
  expect(message).toHaveValue("run the tests");
  expect(host.calls.find((c) => c.fn === "sessions.start")?.args).toMatchObject({ profile: "shell", input: "run the tests" });
  expect(host.calls.some((c) => c.fn === "sessions.attach")).toBe(false);
});

it("ac2_a_bash_turn_streams_as_a_tool_row_with_its_command", async () => {
  let started = false;
  const row = { id: "s1", title: "run the tests", profile: "shell", backend: "claude", workspace: "", updated: 1 };
  const host = fakeWatane({
    "sessions.profiles": () => ({ ok: [shell] }),
    "sessions.check": () => ({ ok: [] }),
    "sessions.list": () => ({ ok: started ? [row] : [] }),
    "sessions.start": () => { started = true; return { ok: "s1" }; },
    "sessions.attach": () => ({ ok: "st1" }),
  });
  render(<Console served={await served(host.w)} />);
  await tick();
  fireEvent.change(screen.getByRole("textbox", { name: "Message" }), { target: { value: "run the tests" } });
  fireEvent.click(screen.getByRole("button", { name: "Start session" }));
  await waitFor(() => expect(host.calls.some((c) => c.fn === "sessions.attach")).toBe(true));
  act(() => host.push({ ...items(
    [1, synced(0)],
    [2, update({ sessionUpdate: "tool_call", toolCallId: "tu1", title: "cargo test", kind: "execute", status: "in_progress", rawInput: { command: "cargo test" } }, 1)],
    [3, update({ sessionUpdate: "tool_call_update", toolCallId: "tu1", status: "completed", content: [{ type: "content", content: { type: "text", text: "test result: ok. 3 passed" } }] }, 2)],
  ), stream: "st1" }));
  expect(await screen.findAllByText("cargo test")).not.toHaveLength(0);
});

// S221 r2 F2.1: the host titles a Bash call "Bash", not its command; a completed call with no ask still shows its command.
it("ac2_a_completed_bash_row_with_no_ask_shows_its_command", async () => {
  let started = false;
  const row = { id: "s1", title: "list the files", profile: "shell", backend: "claude", workspace: "", updated: 1 };
  const host = fakeWatane({
    "sessions.profiles": () => ({ ok: [shell] }),
    "sessions.check": () => ({ ok: [] }),
    "sessions.list": () => ({ ok: started ? [row] : [] }),
    "sessions.start": () => { started = true; return { ok: "s1" }; },
    "sessions.attach": () => ({ ok: "st1" }),
  });
  render(<Console served={await served(host.w)} />);
  await tick();
  fireEvent.change(screen.getByRole("textbox", { name: "Message" }), { target: { value: "list the files" } });
  fireEvent.click(screen.getByRole("button", { name: "Start session" }));
  await waitFor(() => expect(host.calls.some((c) => c.fn === "sessions.attach")).toBe(true));
  act(() => host.push({ ...items(
    [1, synced(0)],
    [2, update({ sessionUpdate: "tool_call", toolCallId: "tu1", title: "Bash", kind: "execute", status: "in_progress", rawInput: { command: "ls" } }, 1)],
    [3, update({ sessionUpdate: "tool_call_update", toolCallId: "tu1", status: "completed", content: [{ type: "content", content: { type: "text", text: "Cargo.toml\nsrc" } }] }, 2)],
  ), stream: "st1" }));
  const card = (await screen.findByText("Done")).closest("section")!;
  const toggle = card.querySelector("button");
  if (toggle && toggle.getAttribute("aria-expanded") === "false") fireEvent.click(toggle);
  expect(screen.getByText("ls")).toBeInTheDocument();
});

// S221 r2 F2.1, as the host streams it: the kernel's Bash call has no kind and no location.
it("ac2_a_bash_row_as_the_kernel_streams_it_shows_its_command", async () => {
  let started = false;
  const row = { id: "s1", title: "list the files", profile: "shell", backend: "claude", workspace: "", updated: 1 };
  const host = fakeWatane({
    "sessions.profiles": () => ({ ok: [shell] }),
    "sessions.check": () => ({ ok: [] }),
    "sessions.list": () => ({ ok: started ? [row] : [] }),
    "sessions.start": () => { started = true; return { ok: "s1" }; },
    "sessions.attach": () => ({ ok: "st1" }),
  });
  render(<Console served={await served(host.w)} />);
  await tick();
  fireEvent.change(screen.getByRole("textbox", { name: "Message" }), { target: { value: "list the files" } });
  fireEvent.click(screen.getByRole("button", { name: "Start session" }));
  await waitFor(() => expect(host.calls.some((c) => c.fn === "sessions.attach")).toBe(true));
  act(() => host.push({ ...items(
    [1, synced(0)],
    [2, update({ sessionUpdate: "tool_call", toolCallId: "tu1", title: "Bash", status: "pending", rawInput: { command: "ls", description: "List files" } }, 1)],
    [3, update({ sessionUpdate: "tool_call_update", toolCallId: "tu1", status: "completed", content: [{ type: "content", content: { type: "text", text: "Cargo.toml\nsrc" } }] }, 2)],
  ), stream: "st1" }));
  const card = (await screen.findByText("Done")).closest("section")!;
  expect(card.querySelector("code.wa-tool-arg")).toHaveTextContent(/^ls$/);
});
