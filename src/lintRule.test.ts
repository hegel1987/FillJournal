// @vitest-environment node
import { ESLint } from "eslint";
import { describe, expect, it } from "vitest";

const SINK_INNER = ["inner", "HTML"].join("");
const SINK_OUTER = ["outer", "HTML"].join("");
const SINK_DANGER = ["dangerouslySet", "InnerHTML"].join("");

describe("ESLint raw HTML sink rules", () => {
  it("forbids raw HTML DOM sinks and dangerous React HTML props across TS, TSX, JS, JSX, MJS, and CJS files while allowing escaped React JSX and safe DOM text", async () => {
    const eslint = new ESLint();

    const forbiddenSamples = [
      {
        label: "TSX dot property inner sink",
        filePath: "src/syntheticLintProbe.tsx",
        code: `export function f(el: HTMLElement, s: string) { el.${SINK_INNER} = s; }`,
      },
      {
        label: "TSX computed property inner sink",
        filePath: "src/syntheticLintProbe.tsx",
        code: `export function f(el: HTMLElement, s: string) { el["${SINK_INNER}"] = s; }`,
      },
      {
        label: "TSX dot property outer sink",
        filePath: "src/syntheticLintProbe.tsx",
        code: `export function f(el: HTMLElement, s: string) { el.${SINK_OUTER} = s; }`,
      },
      {
        label: "TSX JSX dangerous HTML attribute",
        filePath: "src/syntheticLintProbe.tsx",
        code: `export function C({ s }: { s: string }) { return <div ${SINK_DANGER}={{ __html: s }} />; }`,
      },
      {
        label: "TSX Object.defineProperty bypass",
        filePath: "src/syntheticLintProbe.tsx",
        code: `export function f(el: HTMLElement) { Object.defineProperty(el, "${SINK_INNER}", { value: "x" }); }`,
      },
      {
        label: "JS dot property inner sink",
        filePath: "src/example.js",
        code: `export function f(element, source) { element.${SINK_INNER} = source; }`,
      },
      {
        label: "JS dot property outer sink",
        filePath: "src/example.js",
        code: `export function f(element, source) { element.${SINK_OUTER} = source; }`,
      },
      {
        label: "JSX dangerous HTML attribute",
        filePath: "src/example.jsx",
        code: `export function Note({ source }) { return <div ${SINK_DANGER}={{ __html: source }} />; }`,
      },
      {
        label: "MJS computed property inner sink",
        filePath: "src/example.mjs",
        code: `export function f(element, source) { element["${SINK_INNER}"] = source; }`,
      },
      {
        label: "CJS dot property inner sink",
        filePath: "src/example.cjs",
        code: `module.exports = function f(element, source) { element.${SINK_INNER} = source; };`,
      },
    ];

    for (const sample of forbiddenSamples) {
      const [result] = await eslint.lintText(sample.code, {
        filePath: sample.filePath,
      });
      expect(
        result.errorCount,
        `expected ESLint error for ${sample.label}`,
      ).toBeGreaterThan(0);
    }

    const safeSamples = [
      {
        label: "TSX escaped React text",
        filePath: "src/syntheticSafeProbe.tsx",
        code: `export function SafeNote({ body }: { body: string }) { return <div className="trade-note-plain">{body}</div>; }`,
      },
      {
        label: "JS safe textContent assignment",
        filePath: "src/safeExample.js",
        code: `export function setText(element, body) { element.textContent = body; }`,
      },
      {
        label: "JSX escaped React text",
        filePath: "src/safeExample.jsx",
        code: `export function SafeNote({ body }) { return <div>{body}</div>; }`,
      },
      {
        label: "CJS safe textContent assignment",
        filePath: "src/safeExample.cjs",
        code: `module.exports = function setText(element, body) { element.textContent = body; };`,
      },
    ];

    for (const sample of safeSamples) {
      const [safeResult] = await eslint.lintText(sample.code, {
        filePath: sample.filePath,
      });
      expect(
        safeResult.errorCount,
        `expected 0 errors for ${sample.label}: ${JSON.stringify(safeResult.messages)}`,
      ).toBe(0);
      expect(safeResult.warningCount).toBe(0);
    }
  });
});
