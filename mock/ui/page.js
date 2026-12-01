const status = document.getElementById("status");
const form = document.getElementById("install");
form.addEventListener("submit", async (event) => {
  event.preventDefault();
  const fields = new FormData(form);
  try {
    const result = await window.watane.call("script.install", {
      profile: String(fields.get("profile") ?? ""),
      subject: String(fields.get("subject") ?? ""),
      answer: String(fields.get("answer") ?? ""),
      failed: fields.has("failed"),
    });
    status.textContent = JSON.stringify(result);
  } catch (error) {
    status.textContent = String(error);
  }
});
document.getElementById("clear").addEventListener("click", async () => {
  try {
    status.textContent = JSON.stringify(await window.watane.call("script.clear", {}));
  } catch (error) {
    status.textContent = String(error);
  }
});
