// TECHNICAL 18.1: the profile manager is its own document of the kernel's page; it calls only `manage` (9.10).
import "./style.css";
import { mountManager, type Watane } from "./manager";

const root = document.getElementById("root");
const w = (window as unknown as { watane?: Watane }).watane;
if (root) {
  if (w) mountManager(root, w);
  else root.textContent = "The profile manager runs only on the kernel's page.";
}
