import { fileURLToPath } from "node:url";
import { defineConfig } from "astro/config";

const readme = fileURLToPath(new URL("../README.md", import.meta.url));

export default defineConfig({
  // GitHub Pages serves the project under its repository name.
  site: "https://daconjurer.github.io",
  base: "/lab",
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
    // Vite only watches this project, so reload the page when the README changes.
    plugins: [
      {
        name: "watch-readme",
        configureServer(server) {
          server.watcher.add(readme);
        },
      },
    ],
    // Mermaid ships large chunks, loaded only for the diagram types in use.
    build: { chunkSizeWarningLimit: 2048 },
  },
});
