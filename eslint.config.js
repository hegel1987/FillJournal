import js from "@eslint/js";
import tseslint from "typescript-eslint";

const rawHtmlRestrictionRules = {
  "no-restricted-properties": [
    "error",
    {
      property: "innerHTML",
      message:
        "Raw innerHTML access is forbidden. Render text via React escaping or safeMarkdown.",
    },
    {
      property: "outerHTML",
      message:
        "Raw outerHTML access is forbidden. Render text via React escaping or safeMarkdown.",
    },
    {
      property: "dangerouslySetInnerHTML",
      message:
        "dangerouslySetInnerHTML is forbidden. Render text via React escaping or safeMarkdown.",
    },
    {
      property: "insertAdjacentHTML",
      message:
        "insertAdjacentHTML is forbidden. Render text via React escaping or safeMarkdown.",
    },
    {
      property: "setHTMLUnsafe",
      message:
        "setHTMLUnsafe is forbidden. Render text via React escaping or safeMarkdown.",
    },
    {
      object: "document",
      property: "write",
      message: "document.write is forbidden.",
    },
    {
      object: "document",
      property: "writeln",
      message: "document.writeln is forbidden.",
    },
  ],
  "no-restricted-syntax": [
    "error",
    {
      selector: 'JSXAttribute[name.name="dangerouslySetInnerHTML"]',
      message:
        "dangerouslySetInnerHTML is forbidden. Render text via React escaping or safeMarkdown.",
    },
    {
      selector: 'MemberExpression[property.name="innerHTML"]',
      message:
        "Raw innerHTML access is forbidden. Render text via React escaping or safeMarkdown.",
    },
    {
      selector: 'MemberExpression[property.name="outerHTML"]',
      message:
        "Raw outerHTML access is forbidden. Render text via React escaping or safeMarkdown.",
    },
    {
      selector: 'MemberExpression[property.name="dangerouslySetInnerHTML"]',
      message:
        "dangerouslySetInnerHTML is forbidden. Render text via React escaping or safeMarkdown.",
    },
    {
      selector: 'MemberExpression[computed=true][property.value="innerHTML"]',
      message:
        "Computed innerHTML access is forbidden. Render text via React escaping or safeMarkdown.",
    },
    {
      selector: 'MemberExpression[computed=true][property.value="outerHTML"]',
      message:
        "Computed outerHTML access is forbidden. Render text via React escaping or safeMarkdown.",
    },
    {
      selector:
        'MemberExpression[computed=true][property.value="dangerouslySetInnerHTML"]',
      message:
        "Computed dangerouslySetInnerHTML access is forbidden. Render text via React escaping or safeMarkdown.",
    },
    {
      selector: 'Property[key.name="dangerouslySetInnerHTML"]',
      message:
        "dangerouslySetInnerHTML property is forbidden. Render text via React escaping or safeMarkdown.",
    },
    {
      selector: 'Property[key.value="dangerouslySetInnerHTML"]',
      message:
        "dangerouslySetInnerHTML property is forbidden. Render text via React escaping or safeMarkdown.",
    },
    {
      selector: 'Property[key.name="innerHTML"]',
      message:
        "innerHTML property/destructuring is forbidden. Render text via React escaping or safeMarkdown.",
    },
    {
      selector: 'Property[key.value="innerHTML"]',
      message:
        "innerHTML property is forbidden. Render text via React escaping or safeMarkdown.",
    },
    {
      selector: 'Property[key.name="outerHTML"]',
      message:
        "outerHTML property/destructuring is forbidden. Render text via React escaping or safeMarkdown.",
    },
    {
      selector: 'Property[key.value="outerHTML"]',
      message:
        "outerHTML property is forbidden. Render text via React escaping or safeMarkdown.",
    },
    {
      selector:
        "TemplateLiteral[quasis.length=1][quasis.0.value.cooked=/^(innerHTML|outerHTML|dangerouslySetInnerHTML)$/]",
      message:
        "Template-literal access to innerHTML, outerHTML, or dangerouslySetInnerHTML is forbidden.",
    },
    {
      selector:
        "CallExpression[arguments.1.value=/^(innerHTML|outerHTML|dangerouslySetInnerHTML)$/]",
      message:
        "Reflect/Object.defineProperty access to innerHTML, outerHTML, or dangerouslySetInnerHTML is forbidden.",
    },
  ],
};

export default tseslint.config(
  {
    ignores: [
      "dist/**",
      "node_modules/**",
      "target/**",
      "src-tauri/**",
      "crates/**",
      "eslint.config.js",
    ],
  },
  {
    files: ["src/**/*.{ts,tsx,mts,cts}", "vite.config.ts"],
    extends: [js.configs.recommended, ...tseslint.configs.recommended],
    rules: rawHtmlRestrictionRules,
  },
  {
    files: ["**/*.{js,jsx,mjs}"],
    extends: [js.configs.recommended],
    languageOptions: {
      ecmaVersion: "latest",
      sourceType: "module",
      globals: {
        window: "readonly",
        document: "readonly",
        console: "readonly",
        URL: "readonly",
      },
      parserOptions: {
        ecmaFeatures: {
          jsx: true,
        },
      },
    },
    rules: rawHtmlRestrictionRules,
  },
  {
    files: ["**/*.cjs"],
    extends: [js.configs.recommended],
    languageOptions: {
      ecmaVersion: "latest",
      sourceType: "commonjs",
      globals: {
        window: "readonly",
        document: "readonly",
        console: "readonly",
        URL: "readonly",
      },
    },
    rules: rawHtmlRestrictionRules,
  },
);
