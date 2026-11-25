// Bu dosyaya uygulanan AGPL-3.0 ek koşulları depo kökündeki NOTICE.md dosyasındadır.

import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

export default defineConfig({
  plugins: [react()],
  build: {
    outDir: "dist",
    rollupOptions: {
      input: "index.html",
      output: { entryFileNames: "assets/index.js", chunkFileNames: "assets/index.js", assetFileNames: "assets/[name][extname]" },
    },
  },
});
