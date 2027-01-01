import { EditorState, Selection } from 'prosemirror-state';
import { describe, expect, it } from 'vitest';
import { toggleList } from './commands';
import { readMarkdown, schema } from './format';

/** Written in ways that the editor would write differently. */
const UNTIDY = [
  'Title\n=====',
  'One sentence\nper line, with __bold__ and _italic_.',
  '* star\n* list',
  'See [the runbook][run].',
  '|a|b|\n|-|-:|\n|1|2|',
  '<!-- kept -->',
  '    indented code',
  '[run]: /pages/pag_2',
].join('\n\n') + '\n';

/** Types at the end of the block with this number. */
function typeIn(source: string, index: number, text: string) {
  const { doc, write } = readMarkdown(source);
  let at = 0;
  for (let i = 0; i < index; i++) at += doc.child(i).nodeSize;
  // The last place in the block where there can be text.
  const end = Selection.findFrom(doc.resolve(at + doc.child(index).nodeSize - 1), -1, true)!.from;
  return write(EditorState.create({ doc }).tr.insertText(text, end).doc);
}

/** What the editor writes when nothing of the original can be used. */
function rewrite(source: string) {
  const { doc } = readMarkdown(source);
  return readMarkdown('').write(doc);
}

describe('Markdown in the editor', () => {
  it('gives back an unchanged text exactly', () => {
    for (const source of [UNTIDY, '', 'a', 'a\n\n\n\nb\n\n', '[only]: /pages/pag_1\n']) {
      const { doc, write } = readMarkdown(source);
      expect(write(doc)).toBe(source);
    }
  });

  it('only rewrites the block that changed', () => {
    expect(typeIn(UNTIDY, 0, '!')).toBe(UNTIDY.replace('Title\n=====', '# Title!'));
    expect(typeIn(UNTIDY, 2, '!')).toBe(UNTIDY.replace('* star\n* list', '- star\n- list!'));
  });

  it('keeps definitions when the blocks around them change', () => {
    expect(typeIn('a\n\n[x]: /pages/pag_1\n\nb\n', 0, '!')).toBe('a!\n\nb\n\n[x]: /pages/pag_1\n');
  });

  it('writes clean Markdown', () => {
    const clean = [
      '## Roll back',
      'Run `deploy.sh` with **care**, *now*, ~~later~~ or see [this](/pages/pag_1).',
      '- one\n- two\n  - deeper',
      '1. first\n2. second',
      '- [ ] open\n- [x] done',
      '> quoted',
      '```sh\nmake back\n```',
      '| Name | Count |\n| --- | ---: |\n| a \\| b | `x\\|y` |',
      '![A chart](https://example.com/c.png)',
      'a snake_case_name and <kbd>Enter</kbd>',
      '<div>\nraw\n</div>',
      '---',
    ].join('\n\n');
    const written = rewrite(clean);
    expect(written).toBe(clean);
    expect(readMarkdown(written).doc.eq(readMarkdown(clean).doc)).toBe(true);
  });

  it('makes a task list of lines, and takes it away again', () => {
    const { doc, write } = readMarkdown('milk\n');
    let state = EditorState.create({ doc });
    const apply = () => toggleList('task')(state, (tr) => (state = state.apply(tr)));
    apply();
    expect(state.doc.firstChild!.type).toBe(schema.nodes.bullet_list);
    expect(write(state.doc)).toBe('- [ ] milk\n');
    apply();
    expect(write(state.doc)).toBe('milk\n');
  });
});
