// S180-3 AC7 (#121): a sent message's text stays recoverable until the kernel accepted it, also across a reload.
// TECHNICAL 18.6 "Send": the draft leaves the composer at send (S36 r4 rule 2); a copy waits per tab until the `say` returns.
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import type { Actions } from "../kit";
import { Composer } from "./Dock";

beforeEach(() => sessionStorage.clear());
afterEach(cleanup);
const tick = () => act(async () => { await new Promise((r) => setTimeout(r, 20)); });
const box = () => screen.getByRole("textbox", { name: "Message" }) as HTMLTextAreaElement;
const sending = () => sessionStorage.getItem("wa-draft:s:sending");
const actions = (say: (t: string) => Promise<unknown>): Actions => ({ say, stop: vi.fn() } as unknown as Actions);
const mount = (say: (t: string) => Promise<unknown>) => render(<Composer queued={0} actions={actions(say)} draftKey="wa-draft:s" />);
/** What a page that was reloaded in the middle of a `say` left in its tab's storage. */
const left = (text: string) => sessionStorage.setItem("wa-draft:s:sending", JSON.stringify([{ id: "old-page", text }]));

it("ac7_a_copy_of_the_text_is_kept_until_the_say_returns", async () => {
  let accept!: (n: number) => void;
  mount(() => new Promise((r) => { accept = r as (n: number) => void; }));
  fireEvent.change(box(), { target: { value: "my long message" } });
  fireEvent.keyDown(box(), { key: "Enter" });
  expect(box().value).toBe("");
  expect(sessionStorage.getItem("wa-draft:s")).toBeNull(); // S36 r4 rule 2 stays
  expect(sending()).toContain("my long message");
  expect(screen.queryByRole("status")).toBeNull(); // not offered while this page waits for it
  await act(async () => accept(1));
  expect(sending()).toBeNull();
});

it("ac7_a_refused_say_leaves_no_copy_behind", async () => {
  mount(() => Promise.reject({ kind: "refused" }));
  fireEvent.change(box(), { target: { value: "no" } });
  fireEvent.keyDown(box(), { key: "Enter" });
  await tick();
  expect(box().value).toBe("no");
  expect(sending()).toBeNull();
});

it("ac7_after_a_reload_the_unconfirmed_text_is_offered_and_can_be_put_back", () => {
  left("lost in reload");
  mount(() => Promise.resolve(1));
  expect(box().value).toBe(""); // not offered as unsent text (S36 r4 F4.1)
  expect(screen.getByRole("status")).toHaveTextContent("lost in reload");
  fireEvent.click(screen.getByRole("button", { name: "Put it back in the message box" }));
  expect(box().value).toBe("lost in reload");
  expect(sending()).toBeNull();
  expect(screen.queryByRole("status")).toBeNull();
});

it("ac7_discard_forgets_it", () => {
  left("gone");
  mount(() => Promise.resolve(1));
  fireEvent.click(screen.getByRole("button", { name: "Discard" }));
  expect(screen.queryByRole("status")).toBeNull();
  expect(sending()).toBeNull();
});
