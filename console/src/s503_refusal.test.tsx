import { afterEach, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { Actions } from "../kit";
import { fakeKernel } from "../fake/kernel";
import { storyInfo } from "../fake/page";
import { App } from "./App";
import { Composer, Dock } from "./Dock";
import { Sidebar } from "./Sidebar";
import { emptyView, StatusLine } from "../kit";
import { drop, take } from "./taken";

afterEach(cleanup);

it("s503_ac1_refused_attachment_disables_composer_and_marks_sidebar", () => {
  const say = vi.fn();
  const actions = { say, stop: vi.fn() } as unknown as Actions;
  render(<><Sidebar info={storyInfo} turn="idle" refused sessions={[]} /><Composer queued={0} actions={actions} refusal="not-owner" /></>);
  expect(screen.getByRole("textbox", { name: "Message" })).toBeDisabled();
  expect(screen.getByRole("button", { name: "Send message" })).toBeDisabled();
  expect(screen.getByRole("img", { name: "Cannot open" })).toHaveClass("g-failed");
  fireEvent.keyDown(screen.getByRole("textbox", { name: "Message" }), { key: "Enter" });
  expect(say).not.toHaveBeenCalled();
});

it("s512_ac4_324_p1_8_refusal_starts_the_hold_before_any_turn", async () => {
  const { rerender } = render(<Sidebar info={storyInfo} sessions={[]} />);
  const nav = screen.getByRole("navigation", { name: "Sessions" });
  fireEvent.mouseOver(nav, { relatedTarget: document.body });
  rerender(<Sidebar info={storyInfo} refused sessions={[]} />);
  await waitFor(() => expect(nav.querySelector(".wa-group:has([aria-current]) .wa-glabel")?.textContent).toBe("Recent"));
  rerender(<Sidebar info={storyInfo} turn="running" sessions={[]} />);
  expect(nav.querySelector(".wa-group:has([aria-current]) .wa-glabel")?.textContent).toBe("Recent");
  rerender(<Sidebar info={storyInfo} refused sessions={[]} />);
  expect(screen.getByRole("img", { name: "Cannot open" })).toHaveClass("g-failed");
});

it("s512_ac1_324_p1_2_p1_3_app_refusal_blocks_a_typed_message", async () => {
  const kernel = fakeKernel([]);
  let refuse!: (reason: string, refusal?: boolean) => void;
  kernel.attach = async (_session, _after, _message, done) => {
    refuse = done;
    return { ok: true };
  };
  render(<App kernel={kernel} info={storyInfo} />);
  fireEvent.change(screen.getByRole("textbox", { name: "Message" }), { target: { value: "typed before refusal" } });
  await waitFor(() => expect(refuse).toBeTypeOf("function"));
  await act(async () => { refuse("not-owner: the caller does not own this session", true); });
  expect(screen.getByRole("img", { name: "Cannot open" })).toHaveClass("g-failed");
  const input = screen.getByRole("textbox", { name: "Message" });
  expect(input).toBeDisabled();
  expect(input).toHaveValue("typed before refusal");
  expect(screen.getByRole("button", { name: "Send message" })).toBeDisabled();
  fireEvent.keyDown(input, { key: "Enter" });
  expect(kernel.calls.filter((c) => c.name === "say")).toHaveLength(0);
});

it("s512_ac2_324_p1_6_p1_7_refusal_disables_stop_and_queue_actions", () => {
  const id = take("refused", "removed", "undo");
  const actions = { say: vi.fn(), stop: vi.fn(), unqueue: vi.fn() } as unknown as Actions;
  const view = { ...emptyView, attachRefusal: "not-owner", turn: { state: "running", since: 0 }, queue: [{ n: 1, input: "queued" }] } as Parameters<typeof Dock>[0]["view"];
  render(<Dock view={view} actions={actions} onNeedsYou={() => {}} status={<StatusLine view={view} now={0} stopping={false} actions={actions} onNeedsYou={() => {}} />} sessionId="refused" />);
  for (const name of ["Stop", "Edit queued message 1", "Remove from queue", "Stop and send queued message 1", "Undo"]) {
    expect(screen.getByRole("button", { name })).toBeDisabled();
  }
  expect(screen.getByRole("textbox", { name: "Message" })).toBeDisabled();
  expect(screen.getByText("You cannot open this session.", { selector: ".wa-refused span" })).toBeVisible();
  expect(screen.getByRole("img", { name: "Failed" })).toHaveAttribute("data-shape", "triangle");
  expect(screen.getByText("You cannot open this session.", { selector: ".wa-status-word" })).toBeVisible();
  expect(screen.getByRole("textbox", { name: "Message" })).toHaveAttribute("placeholder", "You cannot open this session.");
  drop("refused", id);
});
