// S228-2 (#214): an Enter typed before the kernel lists the profiles waits for the list, or says why Start stayed off; the text stays.
import { afterEach, describe, expect, it } from "vitest";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { Console } from "./Console";
import { served } from "./served";
import { fakeWatane } from "../kit/watane_fake";

afterEach(cleanup);
const tick = (ms = 60) => act(async () => { await new Promise((r) => setTimeout(r, ms)); });
const box = () => screen.getByRole("textbox", { name: "Message" }) as HTMLTextAreaElement;
const enter = () => fireEvent.keyDown(box(), { key: "Enter" });
const statusWith = (t: string) => screen.queryAllByRole("status").find((s) => s.textContent === t);

/** `sessions.profiles` answers only when `answer` is called. */
function lateProfiles(refusals: unknown[] = []) {
  let answer!: (p: unknown[]) => void;
  const list = new Promise<unknown[]>((r) => { answer = r; });
  const f = fakeWatane({
    "sessions.list": () => ({ ok: [] }),
    "sessions.profiles": async () => ({ ok: await list }),
    "sessions.check": () => ({ ok: refusals }),
    "sessions.start": () => ({ ok: "n1" }),
    "sessions.attach": () => ({ ok: "st1" }),
    "sessions.read": () => ({ ok: { entries: [], last: 0 } }),
  });
  return { f, answer: async (p: unknown[]) => { answer(p); await tick(); } };
}
const scratch = [{ name: "scratch", backend: "claude", model: null }];
const starts = (f: ReturnType<typeof fakeWatane>) => f.calls.filter((c) => c.fn === "sessions.start");

describe("regress_S228 Enter while the profiles load", () => {
  it("ac1_ac2_the_launch_waits_and_starts_once_the_profiles_answer", async () => {
    const { f, answer } = lateProfiles();
    render(<Console served={await served(f.w)} />);
    await tick();
    fireEvent.change(box(), { target: { value: "read my notes" } });
    enter();
    await tick();
    expect(starts(f)).toHaveLength(0);
    expect(statusWith("Starts once the kernel lists your profiles.")).toBeTruthy();
    await answer(scratch);
    expect(starts(f)).toHaveLength(1);
    expect(starts(f)[0]!.args.input).toBe("read my notes");
    expect(screen.getByRole("heading", { level: 1, name: "read my notes" })).toBeTruthy();
    expect(screen.queryByRole("heading", { name: "New session" })).toBeNull();
  });
  it("ac3_an_empty_list_says_why_and_keeps_the_text", async () => {
    const { f, answer } = lateProfiles();
    render(<Console served={await served(f.w)} />);
    await tick();
    fireEvent.change(box(), { target: { value: "read my notes" } });
    enter();
    await answer([]);
    expect(starts(f)).toHaveLength(0);
    expect(box().value).toBe("read my notes");
    expect(statusWith("Start is off: no profile is open to you.")).toBeTruthy();
  });
  it("ac4_enter_with_start_off_by_a_refusal_says_why_and_keeps_the_text", async () => {
    const { f, answer } = lateProfiles([{ field: "tools", backend: "openai", model: "gpt-5", reason: "ChatGPT runs no file tools." }]);
    render(<Console served={await served(f.w)} />);
    await answer([{ name: "Tidy", backend: "openai", model: "gpt-5" }]);
    fireEvent.change(box(), { target: { value: "sort it" } });
    expect(statusWith("Start is off: Tidy cannot run on ChatGPT (1 refusal above).")).toBeFalsy();
    enter();
    await tick();
    expect(starts(f)).toHaveLength(0);
    expect(box().value).toBe("sort it");
    expect(statusWith("Start is off: Tidy cannot run on ChatGPT (1 refusal above).")).toBeTruthy();
  });
  it("ac5_clearing_the_box_cancels_the_wait", async () => {
    const { f, answer } = lateProfiles();
    render(<Console served={await served(f.w)} />);
    await tick();
    fireEvent.change(box(), { target: { value: "read my notes" } });
    enter();
    await tick();
    fireEvent.change(box(), { target: { value: "" } });
    await answer(scratch);
    expect(starts(f)).toHaveLength(0);
    expect(screen.queryByText("Enter a message first.")).toBeNull();
  });
});
