const status = document.getElementById("status");
const form = document.getElementById("install");
form.addEventListener("submit", async (event) => {
  event.preventDefault();
  const fields = new FormData(form);
  try {
    const profile = String(fields.get("profile") ?? "");
    const subject = String(fields.get("subject") ?? "");
    const result = await window.watane.call("script.install", {
      profile,
      subject,
      answer: String(fields.get("answer") ?? ""),
      failed: fields.has("failed"),
    });
    status.textContent = result && "ok" in result
      ? `Installed role ${profile} for subject ${subject}`
      : JSON.stringify(result);
  } catch (error) {
    status.textContent = String(error);
  }
});
document.getElementById("clear").addEventListener("click", async () => {
  try {
    const result = await window.watane.call("script.clear", {});
    status.textContent = result && "ok" in result ? "Cleared installed scripts and sessions" : JSON.stringify(result);
  } catch (error) {
    status.textContent = String(error);
  }
});
