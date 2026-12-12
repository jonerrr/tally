import { createRequire } from "node:module";

const require = createRequire(new URL("./frontend/package.json", import.meta.url));

/** @type {import("prettier").Config} */
export default {
  printWidth: 100,
  overrides: [
    {
      files: "frontend/**",
      options: {
        useTabs: true,
        singleQuote: true,
        trailingComma: "none",
        plugins: [require.resolve("prettier-plugin-svelte")],
      },
    },
    {
      files: "frontend/**/*.svelte",
      options: { parser: "svelte" },
    },
  ],
};
