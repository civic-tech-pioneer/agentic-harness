// S180-3 AC5 (#120b): the kernel has `say` (at the end) and `unqueue`, no insert at a place (TECHNICAL 18.6 "Known cost"), so Edit and Undo
// say that the message goes to the end of the queue rather than let her expect its old place.
import { afterEach, expect, it } from "vitest";
import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { fakeKernel } from "../fake/kernel";
import { story } from "../fake/story";
import { storyInfo as INFO } from "../fake/page";
import { App } from "./App";

afterEach(cleanup);
const queue = [JSON.stringify({ _meta: { watane: { type: "queue", inputs: [{ n: 7, input: "first one" }, { n: 8, input: "second one" }] } } })];

async function open() {
  const f = fakeKernel([...story, queue]);
  for (let n = 0; n <= story.length; n++) f.play(n);
  render(<App kernel={f} info={INFO} />);
  await screen.findByRole("button", { name: "Edit queued message 1" });
}

it("ac5_edit_says_the_message_goes_to_the_end_of_the_queue", async () => {
  await open();
  await userEvent.setup().click(screen.getByRole("button", { name: "Edit queued message 1" }));
  expect(await screen.findByText(/Taken out to edit\. It goes to the end of the queue when sent\./)).toBeInTheDocument();
});

it("ac5_undo_says_it_puts_the_message_back_at_the_end", async () => {
  await open();
  await userEvent.setup().click(screen.getAllByRole("button", { name: "Remove from queue" })[0]!);
  expect(await screen.findByRole("button", { name: "Undo" })).toHaveAttribute("title", "Puts it back at the end of the queue");
});

it("r1_p1_3_the_undo_row_says_in_visible_text_that_it_goes_back_at_the_end", async () => {
  await open();
  await userEvent.setup().click(screen.getAllByRole("button", { name: "Remove from queue" })[0]!);
  expect(await screen.findByText(/Undo puts it back at the end\./)).toBeVisible();
});
