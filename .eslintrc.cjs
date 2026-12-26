// Bug-level gate: only rules whose failure is a real defect or a real crash risk.
// `exhaustive-deps` stays a warning until its 29 sites are reviewed one by one.
module.exports = {
  root: true,
  env: { browser: true, es2022: true },
  parser: "@typescript-eslint/parser",
  parserOptions: { ecmaVersion: 2022, sourceType: "module", ecmaFeatures: { jsx: true } },
  plugins: ["@typescript-eslint", "react-hooks"],
  extends: ["eslint:recommended"],
  ignorePatterns: ["dist", "node_modules", "src-tauri"],
  rules: {
    "no-undef": "off",
    "no-unused-vars": "off",
    "@typescript-eslint/no-unused-vars": "error",
    "react-hooks/rules-of-hooks": "error",
    "react-hooks/exhaustive-deps": "warn",
    "no-empty": ["error", { allowEmptyCatch: true }],
    "no-control-regex": "off",
  },
};
