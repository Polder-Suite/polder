/**
 * Markdown to a document that can be edited, and back. Pure functions.
 *
 * What is stored stays Markdown. A block that was not changed is written back
 * exactly as it was, so that saving only changes what the person changed.
 */
import MarkdownIt from 'markdown-it';
import { MarkdownParser, MarkdownSerializer, defaultMarkdownSerializer, type MarkdownSerializerState } from 'prosemirror-markdown';
import { Schema, type Attrs, type DOMOutputSpec, type Node, type NodeSpec } from 'prosemirror-model';

const cell = (tag: 'td' | 'th', role: 'cell' | 'header_cell'): NodeSpec => ({
  content: 'inline*',
  tableRole: role,
  isolating: true,
  attrs: { align: { default: null }, colspan: { default: 1 }, rowspan: { default: 1 }, colwidth: { default: null } },
  parseDOM: [{ tag, getAttrs: (dom) => ({ align: /\bdc-(center|right)\b/.exec(dom.className)?.[1] ?? null }) }],
  // A class and no style: the server does not allow inline styles.
  toDOM: (node): DOMOutputSpec => [tag, node.attrs.align ? { class: `dc-${node.attrs.align}` } : {}, 0],
});

/** Text that the editor shows as it is written, such as raw HTML. */
const verbatim = { attrs: { text: {} }, atom: true, selectable: true } as const;

export const schema = new Schema({
  nodes: {
    doc: { content: 'block+' },
    paragraph: { group: 'block', content: 'inline*', parseDOM: [{ tag: 'p' }], toDOM: () => ['p', 0] },
    heading: {
      group: 'block',
      content: 'inline*',
      defining: true,
      attrs: { level: { default: 1 } },
      // The title of the page is the only first heading, as when reading.
      parseDOM: [2, 3, 4, 5, 6].map((level) => ({ tag: `h${level}`, attrs: { level: level - 1 } })),
      toDOM: (node) => [`h${Math.min(node.attrs.level + 1, 6)}`, 0],
    },
    blockquote: { group: 'block', content: 'block+', defining: true, parseDOM: [{ tag: 'blockquote' }], toDOM: () => ['blockquote', 0] },
    horizontal_rule: { group: 'block', parseDOM: [{ tag: 'hr' }], toDOM: () => ['hr'] },
    code_block: {
      group: 'block',
      content: 'text*',
      marks: '',
      code: true,
      defining: true,
      attrs: { params: { default: '' } },
      parseDOM: [{ tag: 'pre', preserveWhitespace: 'full' }],
      toDOM: () => ['pre', ['code', 0]],
    },
    html_block: {
      ...verbatim,
      group: 'block',
      toDOM: (node) => ['pre', { class: 'dc-raw', contenteditable: 'false' }, node.attrs.text],
    },
    bullet_list: {
      group: 'block',
      content: 'list_item+',
      attrs: { tight: { default: true } },
      parseDOM: [{ tag: 'ul' }],
      toDOM: () => ['ul', 0],
    },
    ordered_list: {
      group: 'block',
      content: 'list_item+',
      attrs: { order: { default: 1 }, tight: { default: true } },
      parseDOM: [{ tag: 'ol', getAttrs: (dom) => ({ order: dom.hasAttribute('start') ? Number(dom.getAttribute('start')) : 1 }) }],
      toDOM: (node) => ['ol', node.attrs.order === 1 ? {} : { start: node.attrs.order }, 0],
    },
    list_item: {
      content: 'block+',
      defining: true,
      /** Not a task, or a task that is or is not done. */
      attrs: { checked: { default: null } },
      parseDOM: [{ tag: 'li', getAttrs: (dom) => ({ checked: dom.dataset.checked === undefined ? null : dom.dataset.checked === 'true' }) }],
      toDOM: (node) => ['li', node.attrs.checked === null ? {} : { 'data-checked': String(node.attrs.checked) }, 0],
    },
    table: {
      group: 'block',
      content: 'table_row+',
      tableRole: 'table',
      isolating: true,
      parseDOM: [{ tag: 'table' }],
      toDOM: () => ['table', { class: 'pl-table' }, ['tbody', 0]],
    },
    table_row: { content: '(table_cell | table_header)*', tableRole: 'row', parseDOM: [{ tag: 'tr' }], toDOM: () => ['tr', 0] },
    table_header: cell('th', 'header_cell'),
    table_cell: cell('td', 'cell'),
    text: { group: 'inline' },
    // Never loaded, as when reading: it shows what the image is called.
    image: {
      group: 'inline',
      inline: true,
      atom: true,
      attrs: { src: {}, alt: { default: '' }, title: { default: null } },
      toDOM: (node) => ['span', { class: 'dc-image', title: node.attrs.src }, `Image: ${node.attrs.alt || 'Image'}`],
    },
    html_inline: {
      ...verbatim,
      group: 'inline',
      inline: true,
      toDOM: (node) => ['code', { class: 'dc-raw' }, node.attrs.text],
    },
    hard_break: { group: 'inline', inline: true, selectable: false, parseDOM: [{ tag: 'br' }], toDOM: () => ['br'] },
  },
  marks: {
    link: {
      attrs: { href: {}, title: { default: null } },
      inclusive: false,
      parseDOM: [{ tag: 'a[href]', getAttrs: (dom) => ({ href: dom.getAttribute('href'), title: dom.getAttribute('title') }) }],
      toDOM: (mark) => ['a', { href: safeHref(mark.attrs.href), title: mark.attrs.title }, 0],
    },
    em: { parseDOM: [{ tag: 'i' }, { tag: 'em' }], toDOM: () => ['em', 0] },
    strong: { parseDOM: [{ tag: 'strong' }, { tag: 'b' }], toDOM: () => ['strong', 0] },
    strikethrough: { parseDOM: [{ tag: 's' }, { tag: 'del' }], toDOM: () => ['s', 0] },
    code: { code: true, parseDOM: [{ tag: 'code' }], toDOM: () => ['code', 0] },
  },
});

/** An address that a browser may open. Anything else stays in the Markdown, but is no link here. */
const safeHref = (href: string) => (/^\s*([a-z][a-z0-9+.-]*:)/i.test(href) && !/^\s*(https?|mailto):/i.test(href) ? undefined : href);

// The same reading as the screen that shows a page.
const tokenizer = new MarkdownIt('commonmark', { html: true, maxNesting: 100 }).enable(['table', 'strikethrough']);

const alignOf = (style: string | null) => /text-align:\s*(center|right)/.exec(style ?? '')?.[1] ?? null;

const parser = new MarkdownParser(schema, tokenizer, {
  paragraph: { block: 'paragraph' },
  heading: { block: 'heading', getAttrs: (token) => ({ level: Number(token.tag.slice(1)) }) },
  blockquote: { block: 'blockquote' },
  hr: { node: 'horizontal_rule' },
  code_block: { block: 'code_block', noCloseToken: true },
  fence: { block: 'code_block', getAttrs: (token) => ({ params: token.info }), noCloseToken: true },
  html_block: { node: 'html_block', getAttrs: (token) => ({ text: token.content.replace(/\n+$/, '') }) },
  bullet_list: { block: 'bullet_list', getAttrs: (_, tokens, i) => ({ tight: isTight(tokens, i) }) },
  ordered_list: {
    block: 'ordered_list',
    getAttrs: (token, tokens, i) => ({ order: Number(token.attrGet('start') ?? 1), tight: isTight(tokens, i) }),
  },
  list_item: { block: 'list_item' },
  table: { block: 'table' },
  thead: { ignore: true },
  tbody: { ignore: true },
  tr: { block: 'table_row' },
  th: { block: 'table_header', getAttrs: (token) => ({ align: alignOf(token.attrGet('style') as string | null) }) },
  td: { block: 'table_cell', getAttrs: (token) => ({ align: alignOf(token.attrGet('style') as string | null) }) },
  image: {
    node: 'image',
    getAttrs: (token) => ({
      src: token.attrGet('src'),
      title: token.attrGet('title') || null,
      alt: token.children?.map((child) => child.content).join('') ?? '',
    }),
  },
  html_inline: { node: 'html_inline', getAttrs: (token) => ({ text: token.content }) },
  hardbreak: { node: 'hard_break' },
  em: { mark: 'em' },
  strong: { mark: 'strong' },
  s: { mark: 'strikethrough' },
  link: { mark: 'link', getAttrs: (token) => ({ href: token.attrGet('href'), title: token.attrGet('title') || null }) },
  code_inline: { mark: 'code', noCloseToken: true },
});

/** A list without empty lines between its items: markdown-it hides its paragraphs. */
function isTight(tokens: readonly { type: string; hidden: boolean }[], i: number) {
  for (let at = i + 1; at < tokens.length; at++) {
    if (tokens[at]!.type !== 'list_item_open') return tokens[at]!.hidden;
  }
  return false;
}

/** Turns `[ ]` and `[x]` at the start of a list item into a task. */
function withTasks(node: Node): Node {
  if (node.isLeaf || node.inlineContent) return node;
  const children: Node[] = [];
  node.forEach((child) => children.push(withTasks(child)));
  let attrs: Attrs = node.attrs;
  const paragraph = children[0];
  if (node.type === schema.nodes.list_item && paragraph?.type === schema.nodes.paragraph) {
    const first = paragraph.firstChild;
    const box = first?.isText && first.marks.length === 0 ? /^\[([ xX])\](\s|$)/.exec(first.text!) : null;
    if (box) {
      attrs = { ...attrs, checked: box[1] !== ' ' };
      children[0] = paragraph.copy(paragraph.content.cut(box[0].length));
    }
  }
  return node.type.create(attrs, children, node.marks);
}

const { nodes, marks } = defaultMarkdownSerializer;

const serializer: MarkdownSerializer = new MarkdownSerializer(
  {
    paragraph: nodes.paragraph!,
    heading: nodes.heading!,
    blockquote: nodes.blockquote!,
    horizontal_rule: nodes.horizontal_rule!,
    code_block: nodes.code_block!,
    ordered_list: nodes.ordered_list!,
    image: nodes.image!,
    hard_break: nodes.hard_break!,
    text: nodes.text!,
    bullet_list: (state, node) => state.renderList(node, '  ', () => '- '),
    list_item: (state, node) => {
      if (node.attrs.checked !== null) state.write(node.attrs.checked ? '[x] ' : '[ ] ');
      state.renderContent(node);
    },
    html_block: (state, node) => {
      state.text(node.attrs.text, false);
      state.closeBlock(node);
    },
    html_inline: (state, node) => state.text(node.attrs.text, false),
    table: writeTable,
  },
  { ...marks, strikethrough: { open: '~~', close: '~~', mixable: true, expelEnclosingWhitespace: true } },
);

/** One row on one line, so a break becomes a space and a bar is escaped. */
function cellText(node: Node): string {
  const paragraph = schema.nodes.paragraph!.create(null, node.content);
  return serializer
    .serialize(schema.nodes.doc!.create(null, paragraph))
    .replace(/\\?\n/g, ' ')
    .replace(/\|/g, '\\|');
}

function writeTable(state: MarkdownSerializerState, table: Node) {
  const rows: string[][] = [];
  const aligns: (string | null)[] = [];
  table.forEach((row, _, index) => {
    const cells: string[] = [];
    row.forEach((one) => {
      if (index === 0) aligns.push(one.attrs.align);
      cells.push(cellText(one));
    });
    rows.push(cells);
  });
  const line = (cells: string[]) => `| ${aligns.map((_, i) => cells[i] ?? '').join(' | ')} |`;
  const rule = aligns.map((align) => (align === 'center' ? ':---:' : align === 'right' ? '---:' : '---'));
  state.text([line(rows[0] ?? []), line(rule), ...rows.slice(1).map(line)].join('\n'), false);
  state.closeBlock(table);
}

const fresh = (node: Node) => serializer.serialize(schema.nodes.doc!.create(null, node));

/** How a block was written. */
interface Origin {
  index: number;
  text: string;
  /** The empty lines, and anything that is not a block, before it. */
  before: string;
}

export interface Read {
  doc: Node;
  /** The Markdown for a document that came from this reading. */
  write: (doc: Node) => string;
}

export function readMarkdown(source: string): Read {
  const text = source.replace(/\r\n?/g, '\n');
  const parsed = withTasks(parser.parse(text));
  const ranges = tokenizer
    .parse(text, {})
    .filter((token) => token.level === 0 && token.nesting !== -1 && token.map)
    .map((token) => token.map!);
  const starts = [0];
  for (let at = text.indexOf('\n'); at >= 0; at = text.indexOf('\n', at + 1)) starts.push(at + 1);
  const offset = (line: number) => starts[line] ?? text.length;

  const origins = new WeakMap<Node, Origin>();
  let end = 0;
  let tail = text;
  // Between blocks there can be text that no block shows, such as `[name]: address`.
  const hidden: string[] = [];
  if (ranges.length === parsed.childCount) {
    ranges.forEach(([from, to], index) => {
      const start = offset(from);
      const block = text.slice(start, offset(to)).replace(/\n+$/, '');
      const before = text.slice(end, start);
      if (before.trim()) hidden.push(before.trim());
      origins.set(parsed.child(index), { index, text: block, before });
      end = start + block.length;
    });
    tail = text.slice(end);
    if (tail.trim() && ranges.length) hidden.push(tail.trim());
  }
  const last = parsed.childCount - 1;

  function write(doc: Node): string {
    let out = '';
    let previous: Origin | undefined;
    let first = true;
    const kept = new Set<string>();
    doc.forEach((node) => {
      const origin = origins.get(node);
      const block = origin ? origin.text : fresh(node);
      if (!block) return;
      const follows = origin && (first ? origin.index === 0 : previous?.index === origin.index - 1);
      const between = follows ? origin.before : first ? '' : '\n\n';
      if (between.trim()) kept.add(between.trim());
      out += between + block;
      previous = origin;
      first = false;
    });
    const atEnd = previous?.index === last;
    if (atEnd && tail.trim()) kept.add(tail.trim());
    const lost = hidden.filter((one) => !kept.has(one));
    if (atEnd) out += tail;
    if (lost.length) out = `${out.replace(/\n+$/, '')}\n\n${lost.join('\n\n')}`;
    // A text that ended with a line break keeps doing that.
    if (out && text.endsWith('\n') && !out.endsWith('\n')) out += '\n';
    return out;
  }

  // Nothing to show, but the text has something, such as only definitions.
  return { doc: parsed, write: (doc) => (doc === parsed ? text : write(doc)) };
}

/** The Markdown of a piece that was copied. */
export const toMarkdown = (doc: Node) => serializer.serialize(doc);
