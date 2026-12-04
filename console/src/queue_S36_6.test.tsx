// S36-6: Alice manages what she queued: Edit, Remove with Undo, Stop and send (TECHNICAL 18.6 "Queue").
import { afterEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { fakeKernel } from "../fake/kernel";
import { story } from "../fake/story";
import { storyInfo as INFO } from "../fake/page";
import { App } from "./App";

afterEach(() => { cleanup(); vi.useRealTimers(); });
const queue = (...xs: string[]) => [JSON.stringify({ _meta: { watane: { type: "queue", inputs: xs.map((input, k) => ({ n: k + 7, input })) } } })];

async function open(opts?: { refuseUnqueue?: boolean }) {
  const f = fakeKernel([...story, queue("first one", "second one")], opts);
  for (let n = 0; n < story.length + 1; n++) f.play(n);
  render(<App kernel={f} info={INFO} />);
  await screen.findByRole("button", { name: "Needs you (1)" });
  const calls = (name: string) => f.calls.filter((c) => c.name === name);
  return { f, calls };
}
const items = () => [...document.querySelectorAll(".wa-queue li .wa-queue-text")].map((e) => e.textContent);
const lines = () => [...document.querySelectorAll(".wa-queue-note")];
const box = () => screen.getByRole("textbox", { name: "Message" }) as HTMLTextAreaElement;
const settle = () => act(async () => { await new Promise((r) => setTimeout(r, 20)); });

describe("S36-6", () => {
  it("ac3_long_queue_preview_preserves_the_original_for_edit", async () => {
    const original = "x".repeat(255 * 1024);
    const kernel = fakeKernel([...story, queue(original)]);
    for (let n = 0; n <= story.length; n++) kernel.play(n);
    render(<App kernel={kernel} info={INFO} />);
    await screen.findByRole("button", { name: "Edit queued message 1" });
    expect(items()[0]?.length).toBeLessThan(300);
    await userEvent.setup().click(screen.getByRole("button", { name: "Edit queued message 1" }));
    expect(box()).toHaveValue(original);
    expect(lines()[0]?.querySelector("bdi")).toHaveTextContent(`${"x".repeat(240)}…`);
  });

  it("ac3_not_running_hides_stop_and_send_but_allows_edit", async () => {
    const stopped = JSON.stringify({ _meta: { watane: { type: "turn", state: { state: "unknown" } } } });
    const kernel = fakeKernel([...story, queue("take me back"), [stopped]]);
    for (let n = 0; n <= story.length + 1; n++) kernel.play(n);
    render(<App kernel={kernel} info={INFO} />);
    expect(await screen.findByText("Not running: watane restarted")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Stop and send queued message 1" })).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Edit queued message 1" })).toBeEnabled();
  });

  it("ac1_edit_takes_the_item_back_first_and_puts_its_text_in_the_composer", async () => {
    const { f, calls } = await open();
    // AGT-F-50
    expect(items()).toEqual(["first one", "second one"]);
    expect(screen.getByText("Queued · 2 of 32 · sent when this turn ends")).toBeVisible();
    const u = userEvent.setup();
    await u.click(screen.getByRole("button", { name: "Edit queued message 1" }));
    await settle();
    expect(box().value).toBe("first one");
    expect(calls("unqueue").map((c) => c.args)).toEqual([["s1", 7]]); // take it back first (S36 r3)
    expect(items()).toEqual(["second one"]);
    await u.type(box(), ", edited{Enter}");
    await settle();
    expect(f.calls.filter((c) => c.name === "say" || c.name === "unqueue").map((c) => [c.name, c.args.at(-1)])).toEqual([["unqueue", 7], ["say", "first one, edited"]]);
  });
  it("ac2_edit_with_typed_text_changes_nothing", async () => {
    const { calls } = await open();
    const u = userEvent.setup();
    await u.type(box(), "typing");
    await u.click(screen.getByRole("button", { name: "Edit queued message 1" }));
    await settle();
    expect(calls("unqueue")).toHaveLength(0);
    expect(lines()).toHaveLength(1);
    expect(lines()[0]!.getAttribute("role")).toBe("status");
    expect(lines()[0]!.textContent).toContain("Finish or clear your message first");
    expect(items()).toEqual(["first one", "second one"]);
    expect(box().value).toBe("typing");
  });
  it("ac3_remove_shows_undo_for_6_s_and_undo_says_the_input_again", async () => {
    const { calls } = await open();
    const u = userEvent.setup();
    const remove = screen.getByRole("button", { name: "Remove from queue", description: "second one" });
    // AGT-F-50
    expect(screen.getByRole("button", { name: "Remove from queue", description: "first one" })).toBeEnabled();
    await u.click(remove);
    await settle();
    expect(calls("unqueue").map((c) => c.args)).toEqual([["s1", 8]]);
    expect(lines()[0]).toHaveTextContent("Removed “second one” from the queue");
    expect(lines()[0]?.querySelector("bdi")).toHaveTextContent("second one");
    await u.click(screen.getByRole("button", { name: "Undo" }));
    expect(calls("say").map((c) => c.args[2])).toEqual(["second one"]);
    expect(screen.queryByRole("button", { name: "Undo" })).toBeNull();
  });
  it("ac3_undo_is_gone_after_6_s", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const { calls } = await open();
    await userEvent.setup({ advanceTimers: vi.advanceTimersByTime }).click(screen.getAllByRole("button", { name: "Remove from queue" })[0]!);
    await settle();
    expect(screen.getByRole("button", { name: "Undo" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Discard" })).not.toBeInTheDocument();
    const list = screen.getByRole("list", { name: "Taken from the queue" });
    const announcement = within(list).getByRole("status");
    expect(announcement).toHaveTextContent(/^Removed “first one” from the queue$/);
    expect(within(announcement).queryByRole("button")).not.toBeInTheDocument();
    act(() => { vi.advanceTimersByTime(5900); });
    expect(screen.getByRole("button", { name: "Undo" })).toBeInTheDocument();
    act(() => { vi.advanceTimersByTime(200); });
    expect(screen.queryByRole("button", { name: "Undo" })).toBeNull();
    expect(screen.getByRole("button", { name: "Discard" })).toBeEnabled();
    expect(within(list).getByRole("status")).toBe(announcement);
    expect(announcement).toHaveTextContent(/^Removed “first one” from the queue$/);
    expect(within(announcement).queryByRole("button")).not.toBeInTheDocument();
    expect(calls("say")).toHaveLength(0);
  });
  it("ac4_stop_and_send_unqueues_then_interrupts_with_the_input", async () => {
    const { calls, f } = await open();
    await userEvent.setup().click(screen.getByRole("button", { name: "Stop and send queued message 2" }));
    await settle();
    // AGT-F-50
    expect(f.calls.filter((c) => c.name === "unqueue" || c.name === "interrupt").map((c) => [c.name, ...c.args])).toEqual([["unqueue", "s1", 8], ["interrupt", "s1", "second one"]]);
    expect(calls("interrupt")).toHaveLength(1);
    expect(document.body.textContent).toContain("Stopping…");
  });
  it("ac5_unknown_input_says_so_and_changes_nothing", async () => {
    const { f, calls } = await open({ refuseUnqueue: true });
    const u = userEvent.setup();
    await u.click(screen.getByRole("button", { name: "Stop and send queued message 1" }));
    await settle();
    expect(lines()[0]!.textContent).toContain("That message was already sent");
    await u.click(screen.getByRole("button", { name: "Edit queued message 1" }));
    await settle();
    expect(lines()[0]!.textContent).toContain("That message was already sent");
    expect(box().value).toBe("");
    expect(f.calls.filter((c) => !["attach", "read"].includes(c.name)).map((c) => c.name)).toEqual(["unqueue", "unqueue"]); // no interrupt, no say
    expect(calls("unqueue")).toHaveLength(2);
  });
  it("ac6_each_control_is_a_named_button_reachable_by_keyboard", async () => {
    await open();
    for (const n of [1, 2]) for (const w of ["Edit", "Stop and send"]) {
      const b = screen.getByRole("button", { name: `${w} queued message ${n}` });
      // AGT-F-52
      expect(b.tabIndex).toBeGreaterThanOrEqual(0);
    }
    const remove = screen.getAllByRole("button", { name: "Remove from queue" });
    expect(remove).toHaveLength(2);
    remove.forEach((b) => expect(b.tabIndex).toBeGreaterThanOrEqual(0));
    const u = userEvent.setup();
    screen.getByRole("button", { name: "Edit queued message 1" }).focus();
    await u.tab();
    expect(screen.getByRole("button", { name: "Stop and send queued message 1" })).toHaveFocus();
    await u.tab();
    expect(screen.getAllByRole("button", { name: "Remove from queue" })[0]!).toHaveFocus();
    await u.keyboard("{Enter}");
    await settle();
    expect(items()).toEqual(["second one"]);
  });
});
