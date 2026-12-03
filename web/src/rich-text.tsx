import DOMPurify from "dompurify";
import { marked } from "marked";
import { useMemo, useState } from "react";
import "./rich-text.css";

export function RichText({
  source,
  className = "",
}: {
  source: string;
  className?: string;
}) {
  const html = useMemo(() => {
    const parsed = marked.parse(source, {
      async: false,
      gfm: true,
      breaks: true,
    });
    return DOMPurify.sanitize(parsed, {
      ALLOWED_TAGS: [
        "p",
        "br",
        "hr",
        "h1",
        "h2",
        "h3",
        "h4",
        "h5",
        "h6",
        "div",
        "span",
        "b",
        "strong",
        "i",
        "em",
        "u",
        "s",
        "del",
        "ins",
        "mark",
        "small",
        "sub",
        "sup",
        "ul",
        "ol",
        "li",
        "dl",
        "dt",
        "dd",
        "blockquote",
        "pre",
        "code",
        "kbd",
        "a",
        "img",
        "table",
        "caption",
        "thead",
        "tbody",
        "tfoot",
        "tr",
        "th",
        "td",
        "details",
        "summary",
      ],
      ALLOWED_ATTR: [
        "href",
        "src",
        "alt",
        "title",
        "start",
        "colspan",
        "rowspan",
        "scope",
        "align",
        "open",
      ],
      ALLOW_DATA_ATTR: false,
      ALLOW_ARIA_ATTR: false,
    });
  }, [source]);
  return (
    <div
      className={`rich-text ${className}`}
      dangerouslySetInnerHTML={{ __html: html }}
    />
  );
}

export function RichTextPreview({
  source,
  label,
}: {
  source: string;
  label: string;
}) {
  const [open, setOpen] = useState(false);
  return (
    <details onToggle={(event) => setOpen(event.currentTarget.open)}>
      <summary>{label}</summary>
      {open && <RichText source={source} />}
    </details>
  );
}
