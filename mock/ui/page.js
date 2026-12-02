const status = document.getElementById("status");
const form = document.getElementById("install");
// A call's error as a person reads it: the host's message, or its JSON when it is not text.
const reason = (error) => (typeof error === "string" ? error : JSON.stringify(error));
async function report(what, call, done) {
  try {
    const result = await call();
    status.textContent = result && "ok" in result
      ? done
      : `${what} failed: ${reason(result && "err" in result ? result.err : result)}`;
  } catch (error) {
    status.textContent = `${what} failed: ${typeof error?.message === "string" ? error.message : reason(error)}`;
  }
}
form.addEventListener("submit", async (event) => {
  event.preventDefault();
  const fields = new FormData(form);
  const profile = String(fields.get("profile") ?? "");
  const subject = String(fields.get("subject") ?? "");
  const failed = fields.has("failed");
  await report("Install", () => window.watane.call("script.install", {
    profile,
    subject,
    answer: String(fields.get("answer") ?? ""),
    failed,
  }), `Installed role ${profile} for subject ${subject}${failed ? " (the turn fails)" : ""}`);
});
document.getElementById("clear").addEventListener("click", () =>
  report("Clear", () => window.watane.call("script.clear", {}), "Cleared installed scripts and sessions"));
