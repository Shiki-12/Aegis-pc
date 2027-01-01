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
  const regex = /(\*\*[^*]+\*\*|`[^`]+`|\[[^\]]+\]\([^)]+\)|https?:\/\/[^\s<]+)/g;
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
    } else if (token.startsWith("`") && token.endsWith("`")) {
      parts.push(
        <code
          key={`${keyPrefix}-c-${idx++}`}
          className="rounded-md bg-zinc-500/15 px-1.5 py-0.5 font-mono text-[11px] font-medium"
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
      const codeLines: string[] = [];
      i++;
      while (i < lines.length && !lines[i].trim().startsWith("```")) {
        codeLines.push(lines[i]);
        i++;
      }
      blocks.push(
        <pre
          key={`code-${i}`}
          className="my-2 overflow-x-auto rounded-xl bg-[#141416] p-3 font-mono text-[11px] leading-relaxed text-zinc-100"
        >
          <code>{codeLines.join("\n")}</code>
        </pre>,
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
        <div key={`tbl-${i}`} className="my-2 overflow-x-auto rounded-xl border border-zinc-500/20">
          <table className="w-full border-collapse text-left text-[11.5px]">
            <thead>
              <tr className="bg-zinc-500/10">
                {headers.map((h, hi) => (
                  <th key={hi} className="aegis-text-primary px-3 py-1.5 font-semibold">
                    {renderInline(h, `th-${i}-${hi}`)}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {rows.map((r, ri) => (
                <tr key={ri} className="border-t border-zinc-500/12">
                  {r.map((cell, ci) => (
                    <td key={ci} className="aegis-text-secondary px-3 py-1.5">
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
          className={`aegis-text-primary font-bold ${
            level === 1 ? "mt-2 text-sm" : level === 2 ? "mt-2 text-[13px]" : "mt-1.5 text-xs"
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
        <ul key={`ul-${i}`} className="my-1.5 ml-4 list-disc space-y-1 text-[12.5px] leading-relaxed">
          {items.map((item, idx) => (
            <li key={idx} className="aegis-text-secondary">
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
        <ol key={`ol-${i}`} className="my-1.5 ml-4 list-decimal space-y-1 text-[12.5px] leading-relaxed">
          {items.map((item, idx) => (
            <li key={idx} className="aegis-text-secondary">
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
      <p key={`p-${i}`} className="aegis-text-secondary my-1 text-[12.5px] leading-relaxed">
        {renderInline(line, `p-${i}`)}
      </p>,
    );
    i++;
  }

  return (
    <div className="space-y-0.5">
      {blocks.map((block, idx) => (
        <Fragment key={idx}>{block}</Fragment>
      ))}
    </div>
  );
}
