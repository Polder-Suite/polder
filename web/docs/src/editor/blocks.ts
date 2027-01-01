/** The block menu that `/` opens, and the hint on an empty line. */
import { setBlockType } from 'prosemirror-commands';
import { Plugin, type Command, type EditorState } from 'prosemirror-state';
import { Decoration, DecorationSet } from 'prosemirror-view';
import { insertDivider, insertTable, toggleCodeBlock, toggleHeading, toggleList, toggleQuote } from './commands';
import { schema } from './format';

export interface Block {
  name: string;
  run: Command;
}

const heading = (level: number): Command => setBlockType(schema.nodes.heading, { level });

/** What can be put on a line. */
const BLOCKS: Block[] = [
  { name: 'Heading 1', run: heading(1) },
  { name: 'Heading 2', run: heading(2) },
  { name: 'Heading 3', run: heading(3) },
  { name: 'Bullet list', run: toggleList('bullet') },
  { name: 'Numbered list', run: toggleList('ordered') },
  { name: 'Task list', run: toggleList('task') },
  { name: 'Quote', run: toggleQuote },
  { name: 'Code block', run: toggleCodeBlock },
  { name: 'Table', run: insertTable },
  { name: 'Divider', run: insertDivider },
];

/** The `/word` that the cursor is at the end of, and what fits it. */
export function slashAt(state: EditorState): { from: number; to: number; blocks: Block[] } | undefined {
  const { empty, $from } = state.selection;
  if (!empty || $from.parent.type !== schema.nodes.paragraph) return undefined;
  const before = $from.parent.textBetween(0, $from.parentOffset, undefined, '\ufffc');
  const found = /(?:^|\s)\/([a-z0-9]*(?: [a-z0-9]*)?)$/i.exec(before);
  if (!found) return undefined;
  const typed = found[1]!.toLowerCase();
  // Without the spaces, so that `/heading2` fits too.
  const plain = (name: string) => name.toLowerCase().replaceAll(' ', '');
  const blocks = BLOCKS.filter((block) => plain(block.name).includes(plain(typed)));
  if (blocks.length === 0) return undefined;
  return { from: $from.pos - typed.length - 1, to: $from.pos, blocks };
}

export const toStyle = (level: number): Command =>
  level === 0 ? setBlockType(schema.nodes.paragraph) : toggleHeading(level);

/** Marks the empty line that the cursor is on, so that it can say what to do. */
export const hint = () =>
  new Plugin({
    props: {
      decorations(state) {
        const { empty, $from } = state.selection;
        if (!empty || $from.depth !== 1 || $from.parent.type !== schema.nodes.paragraph) return null;
        if ($from.parent.content.size > 0) return null;
        const blank = state.doc.childCount === 1 ? ' dc-hint--blank' : '';
        return DecorationSet.create(state.doc, [
          Decoration.node($from.before(), $from.after(), { class: `dc-hint${blank}`, 'data-hint': 'Type / to insert' }),
        ]);
      },
    },
  });
