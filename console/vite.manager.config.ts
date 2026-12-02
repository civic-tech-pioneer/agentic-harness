// TECHNICAL 18.1, 18.2: the profile manager builds into ../ui/manager/ with the console's toolchain, after the console's build (which empties ../ui/).
import { defineConfig } from "vite";

export default defineConfig({
  root: "../manager",
  publicDir: false,
  base: "./",
  build: {
    outDir: "../ui/manager",
    emptyOutDir: false,
    modulePreload: false,
    assetsInlineLimit: 0,
    cssCodeSplit: false,
  },
});
