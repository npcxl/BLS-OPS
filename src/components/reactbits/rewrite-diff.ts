// Adapted from React Bits Rewrite Diff · https://reactbits.dev/micro/rewrite-diff · LICENSE.txt
type RewriteEdit = { id: number; accept: boolean };
export type RewriteReview = { suggestion: string; history: RewriteEdit[]; complete?: boolean };
type Part = { before: string; after: string; id: number };

// Keep Chinese words, emoji and grapheme clusters intact. Older WebViews
// can still compare individual Han characters without splitting Latin words.
type Segmenter = { segment(text: string): Iterable<{ segment: string }> };
const WordSegmenter = (Intl as typeof Intl & {
  Segmenter?: new (locale: string, options: { granularity: "word" }) => Segmenter;
}).Segmenter;
const segmenter = WordSegmenter && new WordSegmenter("zh", { granularity: "word" });
function tokens(text: string) {
  if (segmenter) return Array.from(segmenter.segment(text), item => item.segment);
  return text.match(/\s+|\p{Script=Han}|(?:(?!\p{Script=Han})[\p{L}\p{N}\p{M}])+|[^\s]/gu) ?? [];
}

export function compareRewrite(original: string, suggestion: string) {
  // Avoid thousands of interactive elements for pasted logs or long scripts.
  if (Math.max(original.length, suggestion.length) > 8192) {
    const changed = original !== suggestion;
    return { parts: [{ before: original, after: suggestion, id: changed ? 0 : -1 }], count: changed ? 1 : 0 };
  }
  const a = tokens(original),
    b = tokens(suggestion);
  const parts: Part[] = [];
  let count = 0;
  const push = (before: string, after: string) => {
    const changed = before !== after;
    const last = parts[parts.length - 1];
    if (last && (changed ? last.id >= 0 : last.id < 0)) {
      last.before += before;
      last.after += after;
    } else if (changed && last && parts.length > 1 && !last.before.trim()) {
      const prev = parts[parts.length - 2];
      prev.before += last.before + before;
      prev.after += last.before + after;
      parts.pop();
    } else {
      parts.push({ before, after, id: changed ? count++ : -1 });
    }
  };
  let i = 0,
    j = 0,
    m = a.length,
    n = b.length;
  while (i < m && j < n && a[i] === b[j]) {
    i++;
    j++;
  }
  if (i) push(a.slice(0, i).join(''), b.slice(0, j).join(''));
  while (m > i && n > j && a[m - 1] === b[n - 1]) {
    m--;
    n--;
  }
  const cols = n - j + 1,
    rows = m - i + 1;
  if (rows * cols > 1000000 || i === m || j === n) {
    if (i < m || j < n) push(a.slice(i, m).join(''), b.slice(j, n).join(''));
  } else {
    const lengths = new Uint32Array(rows * cols);
    const at = (x: number, y: number) => (m - x) * cols + n - y;
    for (let x = m - 1; x >= i; x--) {
      for (let y = n - 1; y >= j; y--) {
        lengths[at(x, y)] =
          a[x] === b[y] ? 1 + lengths[at(x + 1, y + 1)] : Math.max(lengths[at(x + 1, y)], lengths[at(x, y + 1)]);
      }
    }
    while (i < m || j < n) {
      if (i < m && j < n && a[i] === b[j]) push(a[i++], b[j++]);
      else if (j === n || (i < m && lengths[at(i + 1, j)] >= lengths[at(i, j + 1)])) push(a[i++], '');
      else push('', b[j++]);
    }
  }
  if (m < a.length) push(a.slice(m).join(''), b.slice(n).join(''));
  if (count > 80) return { parts: [{ before: original, after: suggestion, id: 0 }], count: 1 };
  return { parts, count };
}
