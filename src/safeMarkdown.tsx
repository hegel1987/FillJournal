import { Fragment, ReactNode } from "react";

const MAX_INLINE_DEPTH = 4;

/**
 * Strictly allows only explicit `http://` and `https://` URLs with no ASCII
 * control characters or embedded whitespace. Rejects `javascript:`, `data:`,
 * `vbscript:`, `file:`, `blob:`, protocol-relative (`//...`), and relative URLs.
 */
export function sanitizeSafeMarkdownUrl(rawUrl: string): string | null {
  const trimmed = rawUrl.trim();
  if (!trimmed) {
    return null;
  }
  for (let i = 0; i < trimmed.length; i += 1) {
    const code = trimmed.charCodeAt(i);
    if (code <= 0x20 || code === 0x7f) {
      return null;
    }
  }
  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol !== "https:" && parsed.protocol !== "http:") {
      return null;
    }
    return parsed.href;
  } catch {
    return null;
  }
}

function renderInlineMarkdown(
  text: string,
  keyPrefix: string,
  depth = 0,
): ReactNode[] {
  if (depth >= MAX_INLINE_DEPTH || text.length === 0) {
    return [text];
  }

  const nodes: ReactNode[] = [];
  let plainStart = 0;
  let i = 0;
  let tokenIndex = 0;

  const flushPlain = (end: number) => {
    if (end > plainStart) {
      nodes.push(text.slice(plainStart, end));
    }
  };

  while (i < text.length) {
    const ch = text[i];

    // 1. Inline code span (`code`) — inner text is strictly literal.
    if (ch === "`") {
      const closeIdx = text.indexOf("`", i + 1);
      if (closeIdx > i + 1) {
        flushPlain(i);
        const codeContent = text.slice(i + 1, closeIdx);
        nodes.push(
          <code key={`${keyPrefix}-code-${tokenIndex++}`} className="md-inline-code">
            {codeContent}
          </code>,
        );
        i = closeIdx + 1;
        plainStart = i;
        continue;
      }
    }

    // 2. Markdown images `![alt](url)` are intentionally never turned into
    // `<img>` elements so remote tracking pixels and external media cannot load.
    if (ch === "!" && text[i + 1] === "[") {
      i += 2;
      continue;
    }

    // 3. Links `[label](url)` — strictly restricted to safe http/https URLs.
    if (ch === "[") {
      const closeBracket = text.indexOf("]", i + 1);
      if (
        closeBracket > i + 1 &&
        text[closeBracket + 1] === "("
      ) {
        const closeParen = text.indexOf(")", closeBracket + 2);
        if (closeParen > closeBracket + 2) {
          const label = text.slice(i + 1, closeBracket);
          const rawUrl = text.slice(closeBracket + 2, closeParen);
          const safeHref = sanitizeSafeMarkdownUrl(rawUrl);
          if (safeHref !== null) {
            flushPlain(i);
            nodes.push(
              <a
                key={`${keyPrefix}-link-${tokenIndex++}`}
                href={safeHref}
                target="_blank"
                rel="noopener noreferrer"
                className="md-link"
              >
                {renderInlineMarkdown(
                  label,
                  `${keyPrefix}-l-${tokenIndex}`,
                  depth + 1,
                )}
              </a>,
            );
            i = closeParen + 1;
            plainStart = i;
            continue;
          }
          // Unsafe URL (e.g. javascript:, data:, vbscript:): keep as inert escaped text.
          i = closeParen + 1;
          continue;
        }
      }
    }

    // 4. Bold (`**strong**`)
    if (ch === "*" && text[i + 1] === "*") {
      const closeIdx = text.indexOf("**", i + 2);
      if (closeIdx > i + 2) {
        const inner = text.slice(i + 2, closeIdx);
        if (!inner.startsWith(" ") && !inner.endsWith(" ")) {
          flushPlain(i);
          nodes.push(
            <strong key={`${keyPrefix}-b-${tokenIndex++}`}>
              {renderInlineMarkdown(
                inner,
                `${keyPrefix}-bi-${tokenIndex}`,
                depth + 1,
              )}
            </strong>,
          );
          i = closeIdx + 2;
          plainStart = i;
          continue;
        }
      }
    }

    // 5. Italic (`*em*`)
    if (ch === "*" && text[i + 1] !== "*") {
      const closeIdx = text.indexOf("*", i + 1);
      if (closeIdx > i + 1) {
        const inner = text.slice(i + 1, closeIdx);
        if (!inner.startsWith(" ") && !inner.endsWith(" ")) {
          flushPlain(i);
          nodes.push(
            <em key={`${keyPrefix}-em-${tokenIndex++}`}>
              {renderInlineMarkdown(
                inner,
                `${keyPrefix}-emi-${tokenIndex}`,
                depth + 1,
              )}
            </em>,
          );
          i = closeIdx + 1;
          plainStart = i;
          continue;
        }
      }
    }

    i += 1;
  }

  flushPlain(text.length);
  return nodes;
}

function isHorizontalRule(line: string): boolean {
  const trimmed = line.trim();
  if (trimmed.length < 3) {
    return false;
  }
  const ch = trimmed[0];
  if (ch !== "-" && ch !== "*" && ch !== "_") {
    return false;
  }
  let count = 0;
  for (let i = 0; i < trimmed.length; i += 1) {
    if (trimmed[i] === ch) {
      count += 1;
    } else if (trimmed[i] !== " ") {
      return false;
    }
  }
  return count >= 3;
}

function matchHeading(line: string): { level: number; text: string } | null {
  let hashes = 0;
  while (hashes < 6 && line[hashes] === "#") {
    hashes += 1;
  }
  if (hashes === 0 || line[hashes] !== " ") {
    return null;
  }
  const text = line.slice(hashes + 1).trim();
  if (!text) {
    return null;
  }
  return { level: hashes, text };
}

function matchUnorderedListItem(line: string): string | null {
  const trimmed = line.trimStart();
  if (
    (trimmed.startsWith("- ") || trimmed.startsWith("* ")) &&
    trimmed.length > 2
  ) {
    return trimmed.slice(2);
  }
  return null;
}

function matchOrderedListItem(line: string): string | null {
  const trimmed = line.trimStart();
  let digits = 0;
  while (
    digits < trimmed.length &&
    trimmed[digits] >= "0" &&
    trimmed[digits] <= "9"
  ) {
    digits += 1;
  }
  if (
    digits === 0 ||
    digits > 9 ||
    trimmed[digits] !== "." ||
    trimmed[digits + 1] !== " "
  ) {
    return null;
  }
  return trimmed.slice(digits + 2);
}

function isBlockStart(line: string): boolean {
  const trimmed = line.trim();
  if (!trimmed) {
    return true;
  }
  return (
    trimmed.startsWith("```") ||
    trimmed.startsWith(">") ||
    isHorizontalRule(line) ||
    matchHeading(line) !== null ||
    matchUnorderedListItem(line) !== null ||
    matchOrderedListItem(line) !== null
  );
}

export interface SafeMarkdownProps {
  content: string;
}

/**
 * Pure-React safe Markdown renderer.
 *
 * Never parses or injects raw HTML: all angle-bracket tags (`<script>`,
 * `<img onerror=...>`, `<svg onload=...>`, `<iframe>`, etc.) remain plain
 * React text children escaped automatically by React.
 */
export function SafeMarkdown({ content }: SafeMarkdownProps) {
  const lines = content.replace(/\r\n/g, "\n").split("\n");
  const blocks: ReactNode[] = [];
  let idx = 0;
  let blockKey = 0;

  while (idx < lines.length) {
    const line = lines[idx];
    const trimmed = line.trim();

    if (!trimmed) {
      idx += 1;
      continue;
    }

    // Fenced code block (``` ... ```)
    if (trimmed.startsWith("```")) {
      idx += 1;
      const codeLines: string[] = [];
      while (idx < lines.length && !lines[idx].trim().startsWith("```")) {
        codeLines.push(lines[idx]);
        idx += 1;
      }
      if (idx < lines.length) {
        idx += 1;
      }
      blocks.push(
        <pre key={`blk-${blockKey++}`} className="md-code-block">
          <code>{codeLines.join("\n")}</code>
        </pre>,
      );
      continue;
    }

    // Horizontal rule
    if (isHorizontalRule(line)) {
      blocks.push(<hr key={`blk-${blockKey++}`} className="md-hr" />);
      idx += 1;
      continue;
    }

    // Headings (rendered as h4/h5/h6 so page h1/h2/h3 landmarks remain clean)
    const heading = matchHeading(line);
    if (heading) {
      const key = `blk-${blockKey++}`;
      const children = renderInlineMarkdown(heading.text, key);
      if (heading.level === 1) {
        blocks.push(
          <h4 key={key} className="md-heading md-h1">
            {children}
          </h4>,
        );
      } else if (heading.level === 2) {
        blocks.push(
          <h5 key={key} className="md-heading md-h2">
            {children}
          </h5>,
        );
      } else {
        blocks.push(
          <h6 key={key} className="md-heading md-h3">
            {children}
          </h6>,
        );
      }
      idx += 1;
      continue;
    }

    // Blockquote
    if (trimmed.startsWith(">")) {
      const quoteLines: string[] = [];
      while (idx < lines.length && lines[idx].trim().startsWith(">")) {
        quoteLines.push(lines[idx].trim().replace(/^>\s?/, ""));
        idx += 1;
      }
      const key = `blk-${blockKey++}`;
      blocks.push(
        <blockquote key={key} className="md-quote">
          {quoteLines.map((qLine, lineIdx) => (
            <Fragment key={`${key}-q-${lineIdx}`}>
              {lineIdx > 0 && <br />}
              {renderInlineMarkdown(qLine, `${key}-qi-${lineIdx}`)}
            </Fragment>
          ))}
        </blockquote>,
      );
      continue;
    }

    // Unordered list
    if (matchUnorderedListItem(line) !== null) {
      const items: string[] = [];
      while (idx < lines.length) {
        const item = matchUnorderedListItem(lines[idx]);
        if (item === null) {
          break;
        }
        items.push(item);
        idx += 1;
      }
      const key = `blk-${blockKey++}`;
      blocks.push(
        <ul key={key} className="md-list">
          {items.map((item, itemIdx) => (
            <li key={`${key}-ul-${itemIdx}`}>
              {renderInlineMarkdown(item, `${key}-uli-${itemIdx}`)}
            </li>
          ))}
        </ul>,
      );
      continue;
    }

    // Ordered list
    if (matchOrderedListItem(line) !== null) {
      const items: string[] = [];
      while (idx < lines.length) {
        const item = matchOrderedListItem(lines[idx]);
        if (item === null) {
          break;
        }
        items.push(item);
        idx += 1;
      }
      const key = `blk-${blockKey++}`;
      blocks.push(
        <ol key={key} className="md-list">
          {items.map((item, itemIdx) => (
            <li key={`${key}-ol-${itemIdx}`}>
              {renderInlineMarkdown(item, `${key}-oli-${itemIdx}`)}
            </li>
          ))}
        </ol>,
      );
      continue;
    }

    // Paragraph
    const paraLines: string[] = [line];
    idx += 1;
    while (idx < lines.length && !isBlockStart(lines[idx])) {
      paraLines.push(lines[idx]);
      idx += 1;
    }
    const key = `blk-${blockKey++}`;
    blocks.push(
      <p key={key} className="md-paragraph">
        {paraLines.map((pLine, lineIdx) => (
          <Fragment key={`${key}-p-${lineIdx}`}>
            {lineIdx > 0 && <br />}
            {renderInlineMarkdown(pLine, `${key}-pi-${lineIdx}`)}
          </Fragment>
        ))}
      </p>,
    );
  }

  return <div className="trade-note-markdown">{blocks}</div>;
}
