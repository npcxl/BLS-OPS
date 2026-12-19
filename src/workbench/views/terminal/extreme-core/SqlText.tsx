import { memo, type ReactNode } from "react";
import { StandardSQL } from "@codemirror/lang-sql";
import { classHighlighter, highlightTree } from "@lezer/highlight";

// Never format or normalize the SQL being authorized. Color only the exact
// source ranges so copying the statement gives the reviewed bytes.
export const SqlText = memo(function SqlText({ text }: { text: string }) {
  if (text.length > 32768) return <>{text}</>;
  const nodes: ReactNode[] = [];
  let offset = 0;
  highlightTree(StandardSQL.language.parser.parse(text), classHighlighter, (from, to, classes) => {
    if (from > offset) nodes.push(text.slice(offset, from));
    nodes.push(<span key={from} className={classes}>{text.slice(from, to)}</span>);
    offset = to;
  });
  return <>{nodes}{text.slice(offset)}</>;
});
