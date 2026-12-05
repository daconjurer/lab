import { defineConfig } from "astro/config";

export default defineConfig({
  markdown: {
    // Mermaid fences stay plain code blocks; the page script renders them.
    syntaxHighlight: { type: "shiki", excludeLangs: ["mermaid"] },
    shikiConfig: {
      themes: { light: "github-light", dark: "github-dark" },
      // Emit both palettes as CSS variables so code follows the page theme.
      defaultColor: false,
    },
  },
  // The page imports README.md from the repo root, outside this project.
  vite: {
    server: { fs: { allow: [".."] } },
    // Mermaid ships large chunks, loaded only for the diagram types in use.
    build: { chunkSizeWarningLimit: 2048 },
  },
});
