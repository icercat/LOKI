// Puts the newest words of a reply into spans, so that each one comes into view
// softly when it is added to the page.

interface Node {
  type: string;
  tagName?: string;
  value?: string;
  properties?: Record<string, unknown>;
  children?: Node[];
}

/** Older blocks are done, and thousands of spans would slow the page down. */
const FRESH_BLOCKS = 2;
/** Their words are colored or read as a whole. */
const LEFT_WHOLE = new Set(["pre", "code"]);

const segmenter =
  typeof Intl !== "undefined" && "Segmenter" in Intl
    ? new Intl.Segmenter(undefined, { granularity: "word" })
    : null;

const wordsOf = (text: string) =>
  segmenter ? Array.from(segmenter.segment(text), ({ segment }) => segment) : text.split(/(?<=\s)/);

function soften(node: Node): Node {
  if (!node.children || LEFT_WHOLE.has(node.tagName ?? "")) return node;
  const children = node.children.flatMap((child): Node[] => {
    if (child.type !== "text" || !child.value?.trim()) return [soften(child)];
    return wordsOf(child.value).map((word) => ({
      type: "element",
      tagName: "span",
      properties: { className: ["fresh"] },
      children: [{ type: "text", value: word }],
    }));
  });
  return { ...node, children };
}

export const softenNewest = () => (tree: Node): Node => {
  const children = tree.children ?? [];
  const from = children.length - FRESH_BLOCKS * 2;
  return { ...tree, children: children.map((child, at) => (at >= from ? soften(child) : child)) };
};
