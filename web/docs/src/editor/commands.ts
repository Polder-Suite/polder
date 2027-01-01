/** What the buttons and keys of the editor do. */
import { baseKeymap, chainCommands, exitCode, lift, setBlockType, toggleMark, wrapIn } from 'prosemirror-commands';
import { redo, undo } from 'prosemirror-history';
import { InputRule, inputRules, textblockTypeInputRule, undoInputRule, wrappingInputRule } from 'prosemirror-inputrules';
import { keymap } from 'prosemirror-keymap';
import type { Mark, MarkType, Node, NodeType, ResolvedPos } from 'prosemirror-model';
import { liftListItem, sinkListItem, splitListItem, wrapInList } from 'prosemirror-schema-list';
import { TextSelection, type Command, type EditorState } from 'prosemirror-state';
import { goToNextCell, isInTable } from 'prosemirror-tables';
import { schema } from './format';

const { nodes, marks } = schema;

export type ListKind = 'bullet' | 'ordered' | 'task';

/** The closest block around the selection that fits. */
function around($from: ResolvedPos, fits: (node: Node) => boolean) {
  for (let depth = $from.depth; depth > 0; depth--) {
    const node = $from.node(depth);
    if (fits(node)) return { node, depth, pos: $from.before(depth) };
  }
  return undefined;
}

const isList = (node: Node) => node.type === nodes.bullet_list || node.type === nodes.ordered_list;

export function listKind(state: EditorState): ListKind | undefined {
  const list = around(state.selection.$from, isList);
  if (!list) return undefined;
  if (around(state.selection.$from, (node) => node.type === nodes.list_item)?.node.attrs.checked !== null) return 'task';
  return list.node.type === nodes.ordered_list ? 'ordered' : 'bullet';
}

const inQuote = (state: EditorState) => around(state.selection.$from, (node) => node.type === nodes.blockquote) !== undefined;

/** Puts lines in a list of this kind, changes the kind, or takes them out again. */
export function toggleList(kind: ListKind): Command {
  const type: NodeType = kind === 'ordered' ? nodes.ordered_list : nodes.bullet_list;
  return (state, dispatch, view) => {
    if (listKind(state) === kind) return liftListItem(nodes.list_item)(state, dispatch);
    const checked = kind === 'task' ? false : null;
    const list = around(state.selection.$from, isList);
    if (list) {
      if (dispatch) {
        const tr = state.tr.setNodeMarkup(list.pos, type, { ...list.node.attrs });
        list.node.forEach((item, offset) => {
          tr.setNodeMarkup(list.pos + 1 + offset, undefined, { checked: kind === 'task' ? (item.attrs.checked ?? false) : null });
        });
        dispatch(tr);
      }
      return true;
    }
    return wrapInList(type)(state, dispatch && ((tr) => {
      if (checked !== null) {
        const { from, to } = tr.selection;
        tr.doc.nodesBetween(from, to, (node, pos) => {
          if (node.type === nodes.list_item) tr.setNodeMarkup(pos, undefined, { checked });
        });
      }
      dispatch(tr);
    }), view);
  };
}

export const toggleHeading = (level: number): Command => (state, dispatch) => {
  const { parent } = state.selection.$from;
  const same = parent.type === nodes.heading && parent.attrs.level === level;
  return setBlockType(same ? nodes.paragraph : nodes.heading, same ? {} : { level })(state, dispatch);
};

export const toggleQuote: Command = (state, dispatch) =>
  inQuote(state) ? lift(state, dispatch) : wrapIn(nodes.blockquote)(state, dispatch);

export const toggleCodeBlock: Command = (state, dispatch) => {
  const code = state.selection.$from.parent.type === nodes.code_block;
  return setBlockType(code ? nodes.paragraph : nodes.code_block)(state, dispatch);
};

export const insertDivider: Command = (state, dispatch) => {
  if (isInTable(state)) return false;
  dispatch?.(state.tr.replaceSelectionWith(nodes.horizontal_rule.create()).scrollIntoView());
  return true;
};

export const insertTable: Command = (state, dispatch) => {
  if (isInTable(state) || state.selection.$from.depth === 0) return false;
  if (dispatch) {
    const row = (type: NodeType) => nodes.table_row.create(null, [type.create(), type.create()]);
    const table = nodes.table.create(null, [row(nodes.table_header), row(nodes.table_cell), row(nodes.table_cell)]);
    // After the block that the cursor is in, or in its place when that one is empty.
    const { $from } = state.selection;
    const empty = $from.parent.type === nodes.paragraph && $from.parent.content.size === 0;
    const at = empty ? $from.before() : $from.after(1);
    const tr = empty ? state.tr.replaceWith(at, $from.after(), table) : state.tr.insert(at, table);
    dispatch(tr.setSelection(TextSelection.near(tr.doc.resolve(at + 1))).scrollIntoView());
  }
  return true;
};

export function markActive(state: EditorState, type: MarkType) {
  const { from, to, empty, $from } = state.selection;
  return empty ? Boolean(type.isInSet(state.storedMarks ?? $from.marks())) : state.doc.rangeHasMark(from, to, type);
}

/** The link that the cursor is in or that the selection touches, with all of its text. */
export function linkAt(state: EditorState): { mark: Mark; from: number; to: number } | undefined {
  const { $from, from, to, empty } = state.selection;
  let found: { mark: Mark; from: number; to: number } | undefined;
  $from.parent.forEach((child, offset) => {
    const start = $from.start() + offset;
    const end = start + child.nodeSize;
    const mark = marks.link.isInSet(child.marks);
    if (!mark) return;
    // Twins that touch are one link, split by other marks.
    if (found && found.to === start && found.mark.eq(mark)) found.to = end;
    else if (!found || found.to < from) {
      if (empty ? start <= from && end >= from : start < to && end > from) found = { mark, from: start, to: end };
    }
  });
  return found;
}

const splitTask: Command = (state, dispatch) => {
  const item = around(state.selection.$from, (node) => node.type === nodes.list_item);
  if (!item) return false;
  return splitListItem(nodes.list_item, { checked: item.node.attrs.checked === null ? null : false })(state, dispatch);
};

const hardBreak: Command = chainCommands(exitCode, (state, dispatch) => {
  const { parent } = state.selection.$from;
  // A heading and a table row are one line in Markdown.
  if (parent.type !== nodes.paragraph) return false;
  dispatch?.(state.tr.replaceSelectionWith(nodes.hard_break.create()).scrollIntoView());
  return true;
});

export const keys = () => [
  keymap({
    'Mod-z': undo,
    'Shift-Mod-z': redo,
    'Mod-y': redo,
    'Mod-b': toggleMark(marks.strong),
    'Mod-i': toggleMark(marks.em),
    'Mod-e': toggleMark(marks.code),
    'Shift-Mod-7': toggleList('ordered'),
    'Shift-Mod-8': toggleList('bullet'),
    Enter: splitTask,
    'Shift-Enter': hardBreak,
    'Mod-Enter': exitCode,
    // Only in a list or a table, so that Tab still leaves the editor elsewhere.
    Tab: chainCommands(goToNextCell(1), sinkListItem(nodes.list_item)),
    'Shift-Tab': chainCommands(goToNextCell(-1), liftListItem(nodes.list_item)),
    Backspace: undoInputRule,
  }),
  keymap(baseKeymap),
];

/** `**bold**` and friends, once the closing mark is typed. */
function markRule(pattern: RegExp, type: MarkType) {
  return new InputRule(pattern, (state, match, from, to) => {
    const [all, before = '', , inner = ''] = match;
    const start = from + before.length;
    const tr = state.tr;
    // The last character of the closing mark is not in the text yet.
    tr.insertText(inner, start, to);
    tr.addMark(start, start + inner.length, type.create());
    tr.removeStoredMark(type);
    return all ? tr : null;
  });
}

/** Typing Markdown turns into what it means. */
export const typing = () =>
  inputRules({
    rules: [
      textblockTypeInputRule(/^(#{1,5})\s$/, nodes.heading, (match) => ({ level: match[1]!.length })),
      textblockTypeInputRule(/^```$/, nodes.code_block),
      wrappingInputRule(/^\s*>\s$/, nodes.blockquote),
      wrappingInputRule(/^\s*([-+*])\s$/, nodes.bullet_list),
      wrappingInputRule(/^(\d+)\.\s$/, nodes.ordered_list, (match) => ({ order: Number(match[1]) })),
      new InputRule(/^\[([ xX]?)\]\s$/, (state, match, from, to) => {
        const item = around(state.selection.$from, (node) => node.type === nodes.list_item);
        if (!item || item.node.attrs.checked !== null) return null;
        return state.tr.delete(from, to).setNodeMarkup(item.pos, undefined, { checked: match[1]!.toLowerCase() === 'x' });
      }),
      markRule(/(^|[^*])(\*\*)([^*\s](?:[^*]*[^*\s])?)\*\*$/, marks.strong),
      markRule(/(^|[^*])(\*)([^*\s](?:[^*]*[^*\s])?)\*$/, marks.em),
      markRule(/(^|[^~])(~~)([^~\s](?:[^~]*[^~\s])?)~~$/, marks.strikethrough),
      markRule(/(^|[^`])(`)([^`]+)`$/, marks.code),
    ],
  });
