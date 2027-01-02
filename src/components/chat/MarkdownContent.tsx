import { Fragment, type ReactNode } from "react";
import { isSafeExternalUrl, openSafeExternalUrl } from "../../utils/safeExternalUrl";

interface MarkdownContentProps {
  text: string;
}

/**
 * Lightweight Markdown renderer with no raw HTML.
 * Supports headings, bold, inline code, fenced code blocks, lists, tables, and http/https links.
 */
function stripRawHtml(text: string): string {
  return text.replace(/<!--[\s\S]*?-->/g, "").replace(/<\/?[a-zA-Z][^>]*>/g, "");
}

function renderInline(line: string, keyPrefix: string): ReactNode[] {
  const parts: ReactNode[] = [];
  const regex = /(\*\*[^*]+\*\*|\*[^*\n]+\*|`[^`]+`|\[[^\]]+\]\([^)]+\)|https?:\/\/[^\s<]+)/g;
  let lastIndex = 0;
  let match: RegExpExecArray | null;
  let idx = 0;

  while ((match = regex.exec(line)) !== null) {
    if (match.index > lastIndex) {
      parts.push(line.slice(lastIndex, match.index));
    }
    const token = match[0];
    if (token.startsWith("**") && token.endsWith("**")) {
      parts.push(
        <strong key={`${keyPrefix}-b-${idx++}`} className="aegis-text-primary font-semibold">
          {token.slice(2, -2)}
        </strong>,
      );
    } else if (token.startsWith("*") && token.endsWith("*") && token.length > 2) {
      parts.push(
        <em key={`${keyPrefix}-i-${idx++}`} className="italic">
          {token.slice(1, -1)}
        </em>,
      );
    } else if (token.startsWith("`") && token.endsWith("`")) {
      parts.push(
        <code
          key={`${keyPrefix}-c-${idx++}`}
          className="aegis-text-primary rounded-md bg-zinc-500/16 px-1.5 py-0.5 font-mono text-[13px] font-medium"
        >
          {token.slice(1, -1)}
        </code>,
      );
    } else if (token.startsWith("[") && token.includes("](")) {
      const linkMatch = token.match(/^\[([^\]]+)\]\(([^)]+)\)$/);
      const label = linkMatch?.[1] ?? token;
      const href = (linkMatch?.[2] ?? "").trim();
      if (isSafeExternalUrl(href)) {
        parts.push(
          <button
            key={`${keyPrefix}-a-${idx++}`}
            type="button"
            onClick={() => void openSafeExternalUrl(href)}
            className="aegis-text-primary font-semibold underline decoration-zinc-400/70 underline-offset-2"
          >
            {label}
          </button>,
        );
      } else {
        parts.push(label);
      }
    } else if (isSafeExternalUrl(token)) {
      parts.push(
        <button
          key={`${keyPrefix}-u-${idx++}`}
          type="button"
          onClick={() => void openSafeExternalUrl(token)}
          className="aegis-text-primary font-semibold underline decoration-zinc-400/70 underline-offset-2"
        >
          {token}
        </button>,
      );
    } else {
      parts.push(token);
    }
    lastIndex = match.index + token.length;
  }

  if (lastIndex < line.length) {
    parts.push(line.slice(lastIndex));
  }
  return parts;
}

export function MarkdownContent({ text }: MarkdownContentProps) {
  const lines = stripRawHtml(text).replace(/\r\n/g, "\n").split("\n");
  const blocks: ReactNode[] = [];
  let i = 0;

  while (i < lines.length) {
    const line = lines[i];

    if (line.trim().startsWith("```")) {
      const lang = line.trim().slice(3).trim();
      const codeLines: string[] = [];
      i++;
      while (i < lines.length && !lines[i].trim().startsWith("```")) {
        codeLines.push(lines[i]);
        i++;
      }
      blocks.push(
        <div
          key={`code-${i}`}
          className="my-3 overflow-hidden rounded-2xl border border-zinc-500/20 bg-[#0e1016]"
        >
          {lang && (
            <div className="border-b border-white/8 bg-white/[0.03] px-3.5 py-1.5 font-mono text-[11px] font-medium text-zinc-400">
              {lang}
            </div>
          )}
          <pre className="overflow-x-auto px-4 py-3.5 font-mono text-[12.5px] leading-[1.65] text-zinc-100">
            <code>{codeLines.join("\n")}</code>
          </pre>
        </div>,
      );
      i++;
      continue;
    }

    if (
      line.includes("|") &&
      i + 1 < lines.length &&
      /^\s*\|?[\s:-]+\|[\s|:-]+\|?\s*$/.test(lines[i + 1])
    ) {
      const parseRow = (row: string) =>
        row
          .trim()
          .replace(/^\|/, "")
          .replace(/\|$/, "")
          .split("|")
          .map((c) => c.trim());

      const headers = parseRow(line);
      i += 2;
      const rows: string[][] = [];
      while (i < lines.length && lines[i].includes("|") && lines[i].trim().length > 0) {
        rows.push(parseRow(lines[i]));
        i++;
      }
      blocks.push(
        <div key={`tbl-${i}`} className="my-3 overflow-x-auto rounded-2xl border border-zinc-500/20">
          <table className="w-full border-collapse text-left text-[13.5px] leading-[1.55]">
            <thead>
              <tr className="bg-zinc-500/10">
                {headers.map((h, hi) => (
                  <th
                    key={hi}
                    className="aegis-text-primary px-4 py-2.5 text-[12.5px] font-semibold tracking-[0.005em]"
                  >
                    {renderInline(h, `th-${i}-${hi}`)}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {rows.map((r, ri) => (
                <tr
                  key={ri}
                  className="border-t border-zinc-500/12 transition-colors hover:bg-zinc-500/[0.04]"
                >
                  {r.map((cell, ci) => (
                    <td
                      key={ci}
                      className={`px-4 py-2.5 ${
                        ci === 0 ? "aegis-text-primary font-medium" : "aegis-text-secondary"
                      }`}
                    >
                      {renderInline(cell, `td-${i}-${ri}-${ci}`)}
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>,
      );
      continue;
    }

    const headingMatch = line.match(/^(#{1,3})\s+(.+)$/);
    if (headingMatch) {
      const level = headingMatch[1].length;
      blocks.push(
        <p
          key={`h-${i}`}
          className={`aegis-text-primary font-semibold ${
            level === 1
              ? "mt-5 mb-2 text-[17.5px] leading-snug tracking-[-0.018em] first:mt-0"
              : level === 2
                ? "mt-4 mb-1.5 text-[15.5px] leading-snug tracking-[-0.014em] first:mt-0"
                : "mt-3.5 mb-1 text-[14.5px] leading-snug tracking-[-0.01em] first:mt-0"
          }`}
        >
          {renderInline(headingMatch[2], `h-${i}`)}
        </p>,
      );
      i++;
      continue;
    }

    if (/^\s*[-*]\s+/.test(line)) {
      const items: string[] = [];
      while (i < lines.length && /^\s*[-*]\s+/.test(lines[i])) {
        items.push(lines[i].replace(/^\s*[-*]\s+/, ""));
        i++;
      }
      blocks.push(
        <ul
          key={`ul-${i}`}
          className="my-2.5 ml-5 list-disc space-y-1.5 text-[14.5px] leading-[1.7] tracking-[-0.006em] marker:text-zinc-500"
        >
          {items.map((item, idx) => (
            <li key={idx} className="aegis-text-primary pl-0.5">
              {renderInline(item, `ul-${i}-${idx}`)}
            </li>
          ))}
        </ul>,
      );
      continue;
    }

    if (/^\s*\d+\.\s+/.test(line)) {
      const items: string[] = [];
      while (i < lines.length && /^\s*\d+\.\s+/.test(lines[i])) {
        items.push(lines[i].replace(/^\s*\d+\.\s+/, ""));
        i++;
      }
      blocks.push(
        <ol
          key={`ol-${i}`}
          className="my-2.5 ml-5 list-decimal space-y-1.5 text-[14.5px] leading-[1.7] tracking-[-0.006em] marker:font-medium marker:text-zinc-500"
        >
          {items.map((item, idx) => (
            <li key={idx} className="aegis-text-primary pl-0.5">
              {renderInline(item, `ol-${i}-${idx}`)}
            </li>
          ))}
        </ol>,
      );
      continue;
    }

    if (!line.trim()) {
      i++;
      continue;
    }

    blocks.push(
      <p
        key={`p-${i}`}
        className="aegis-text-primary my-2 text-[14.5px] leading-[1.72] tracking-[-0.006em] first:mt-0 last:mb-0"
      >
        {renderInline(line, `p-${i}`)}
      </p>,
    );
    i++;
  }

  return (
    <div className="aegis-chat-prose space-y-1">
      {blocks.map((block, idx) => (
        <Fragment key={idx}>{block}</Fragment>
      ))}
    </div>
  );
}
