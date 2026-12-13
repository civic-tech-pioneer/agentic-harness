import { afterEach, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import type { Actions } from "../kit";
import { storyInfo } from "../fake/page";
import { Composer } from "./Dock";
import { Sidebar } from "./Sidebar";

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
