/**
 * The text as it is shown, editable where it stands. It reads and gives Markdown.
 * The buttons are in a bar that stays at the top, and `/` on a line opens a menu
 * of what can be put there.
 */
import 'prosemirror-view/style/prosemirror.css';
import { useEffect, useId, useRef, useState, type FormEvent, type ReactNode } from 'react';
import { toggleMark } from 'prosemirror-commands';
import { history, redo, undo } from 'prosemirror-history';
import { Slice, type Node } from 'prosemirror-model';
import { EditorState, Plugin, type Command } from 'prosemirror-state';
import {
  addColumnAfter,
  addRowAfter,
  deleteColumn,
  deleteRow,
  deleteTable,
  isInTable,
  tableEditing,
} from 'prosemirror-tables';
import { EditorView, type NodeView } from 'prosemirror-view';
import { Button, Dialog, Icon, Select, TextField } from '@polder/ui';
import { hint, slashAt, toStyle, type Block } from '../editor/blocks';
import {
  insertDivider,
  insertTable,
  keys,
  linkAt,
  listKind,
  markActive,
  toggleCodeBlock,
  toggleList,
  toggleQuote,
  typing,
} from '../editor/commands';
import { readMarkdown, schema, toMarkdown, type Read } from '../editor/format';
import { ToolIcon } from './ToolIcon';

/** There is always a line to type on below the last block. Empty, it is not saved. */
const lastLine = () =>
  new Plugin({
    appendTransaction: (_, __, state) => {
      const { lastChild } = state.doc;
      if (lastChild?.type === schema.nodes.paragraph) return null;
      return state.tr.insert(state.doc.content.size, schema.nodes.paragraph.create());
    },
  });

function stateFor(read: Read) {
  const state = EditorState.create({
    doc: read.doc,
    plugins: [typing(), ...keys(), history(), tableEditing(), lastLine(), hint()],
  });
  if (state.doc.lastChild?.type === schema.nodes.paragraph) return state;
  return state.apply(state.tr.insert(state.doc.content.size, schema.nodes.paragraph.create()).setMeta('addToHistory', false));
}

/** A list item, with a box to tick when it is a task. */
function listItem(first: Node, view: EditorView, getPos: () => number | undefined): NodeView {
  const dom = document.createElement('li');
  const content = document.createElement('div');
  let node = first;
  let box: HTMLInputElement | undefined;
  if (node.attrs.checked !== null) {
    dom.className = 'dc-task';
    box = document.createElement('input');
    box.type = 'checkbox';
    box.contentEditable = 'false';
    box.checked = node.attrs.checked;
    box.setAttribute('aria-label', 'Done');
    box.addEventListener('change', () => {
      const pos = getPos();
      if (pos !== undefined) view.dispatch(view.state.tr.setNodeMarkup(pos, undefined, { checked: box!.checked }));
    });
    dom.append(box);
  }
  dom.append(content);
  return {
    dom,
    contentDOM: content,
    update(next) {
      if (next.type !== node.type || (next.attrs.checked === null) !== (node.attrs.checked === null)) return false;
      node = next;
      if (box) box.checked = next.attrs.checked;
      return true;
    },
    stopEvent: (event) => event.target === box,
    ignoreMutation: (mutation) => mutation.target === box,
  };
}

interface LinkDraft {
  href: string;
  text: string;
  /** Without a selection or a link there is no text to link yet. */
  needsText: boolean;
  exists: boolean;
}

interface Slash {
  from: number;
  to: number;
  blocks: Block[];
  active: number;
  top: number;
  left: number;
}

export function RichText({ label, value, onChange, actions, above, children, autoFocus }: {
  label: string;
  value: string;
  onChange: (value: string) => void;
  /** At the end of the bar, such as Save. */
  actions?: ReactNode;
  /** Between the bar and the sheet, such as where the page is. */
  above?: ReactNode;
  /** On the sheet, above the text, such as the title. */
  children?: ReactNode;
  autoFocus?: boolean;
}) {
  const id = useId();
  const menuId = useId();
  const mount = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView>(undefined);
  const read = useRef<Read>(undefined);
  /** The Markdown that the editor holds, to tell a change from outside from its own. */
  const held = useRef(value);
  const report = useRef(onChange);
  report.current = onChange;
  const [state, setState] = useState<EditorState>();
  const [link, setLink] = useState<LinkDraft>();
  const [slash, setSlash] = useState<Slash>();
  // The same for the keys, which the editor handles outside React.
  const menu = useRef<Slash>(undefined);
  const first = useRef(autoFocus);

  function showMenu(next: Slash | undefined) {
    menu.current = next;
    setSlash(next);
  }

  function insert(block: Block) {
    const editor = view.current!;
    const open = menu.current!;
    showMenu(undefined);
    editor.dispatch(editor.state.tr.delete(open.from, open.to));
    block.run(editor.state, editor.dispatch, editor);
    editor.focus();
  }

  /** Opens by typing, and stays only while the cursor is behind the `/`. */
  function follow(editor: EditorView, typed: boolean) {
    const found = (typed || menu.current) && slashAt(editor.state);
    if (!found) return showMenu(undefined);
    let at = { top: 0, left: 0 };
    try {
      const cursor = editor.coordsAtPos(found.from);
      const box = mount.current!.getBoundingClientRect();
      at = { top: cursor.bottom - box.top + 4, left: Math.max(0, Math.min(cursor.left - box.left, box.width - 220)) };
    } catch {
      // Without a layout there is no place to measure, and the menu is at the start.
    }
    const active = menu.current?.from === found.from ? Math.min(menu.current.active, found.blocks.length - 1) : 0;
    showMenu({ ...found, ...at, active });
  }

  function menuKey(event: KeyboardEvent) {
    const open = menu.current;
    if (!open) return false;
    const count = open.blocks.length;
    if (event.key === 'ArrowDown') showMenu({ ...open, active: (open.active + 1) % count });
    else if (event.key === 'ArrowUp') showMenu({ ...open, active: (open.active + count - 1) % count });
    else if (event.key === 'Enter' || event.key === 'Tab') insert(open.blocks[open.active]!);
    else if (event.key === 'Escape') showMenu(undefined);
    else return false;
    return true;
  }
  const keyDown = useRef(menuKey);
  keyDown.current = menuKey;
  const changed = useRef(follow);
  changed.current = follow;

  useEffect(() => {
    read.current = readMarkdown(held.current);
    const editor: EditorView = new EditorView(mount.current!, {
      state: stateFor(read.current),
      attributes: {
        class: 'dc-markdown reading',
        role: 'textbox',
        'aria-multiline': 'true',
        'aria-label': label,
      },
      nodeViews: { list_item: listItem },
      handleKeyDown: (_, event) => keyDown.current(event),
      handleDOMEvents: {
        blur: () => {
          showMenu(undefined);
          return false;
        },
      },
      dispatchTransaction(transaction) {
        const next = editor.state.apply(transaction);
        editor.updateState(next);
        setState(next);
        changed.current(editor, transaction.docChanged);
        if (next.doc.eq(transaction.before)) return;
        held.current = read.current!.write(next.doc);
        report.current(held.current);
      },
      // Plain text that is pasted is Markdown, and copied text is too.
      clipboardTextParser: (text) => Slice.maxOpen(readMarkdown(text).doc.content),
      clipboardTextSerializer: (slice) => {
        const { content } = slice;
        const block = content.firstChild?.isInline ? schema.nodes.paragraph.create(null, content) : content;
        try {
          const doc = schema.nodes.doc.create(null, block);
          doc.check();
          return toMarkdown(doc);
        } catch {
          return content.textBetween(0, content.size, '\n\n');
        }
      },
    });
    view.current = editor;
    setState(editor.state);
    if (first.current) editor.focus();
    first.current = false;
    return () => {
      editor.destroy();
      view.current = undefined;
    };
  }, [id, label]);

  // Such as a draft that is brought back, or someone else's text.
  useEffect(() => {
    if (!view.current || value === held.current) return;
    held.current = value;
    read.current = readMarkdown(value);
    view.current.updateState(stateFor(read.current));
    setState(view.current.state);
    showMenu(undefined);
  }, [value]);

  // So that a screen reader reads the choice while the focus stays in the text.
  useEffect(() => {
    const dom = view.current?.dom;
    if (!dom) return;
    if (slash) {
      dom.setAttribute('aria-controls', menuId);
      dom.setAttribute('aria-activedescendant', `${menuId}-${slash.active}`);
    } else {
      dom.removeAttribute('aria-controls');
      dom.removeAttribute('aria-activedescendant');
    }
  }, [slash, menuId]);

  function run(command: Command) {
    const editor = view.current!;
    command(editor.state, editor.dispatch, editor);
    editor.focus();
  }

  function openLink() {
    const now = view.current!.state;
    const found = linkAt(now);
    setLink({
      href: found ? String(found.mark.attrs.href) : '',
      text: '',
      needsText: !found && now.selection.empty,
      exists: found !== undefined,
    });
  }

  function saveLink(next: LinkDraft | null) {
    const editor = view.current!;
    const now = editor.state;
    const found = linkAt(now);
    const from = found ? Math.min(found.from, now.selection.from) : now.selection.from;
    const to = found ? Math.max(found.to, now.selection.to) : now.selection.to;
    const tr = now.tr.removeMark(from, to, schema.marks.link);
    const href = next?.href.trim();
    if (href) {
      const mark = schema.marks.link.create({ href });
      if (from === to) tr.insert(from, schema.text(next!.text.trim() || href, [mark]));
      else tr.addMark(from, to, mark);
    }
    editor.dispatch(tr);
    setLink(undefined);
    // After the dialog has given the focus back.
    setTimeout(() => view.current?.focus());
  }

  function submitLink(event: FormEvent) {
    event.preventDefault();
    // The page's own form is around this one.
    event.stopPropagation();
    saveLink(link!);
  }

  const tool = (name: string, sign: ReactNode, command: Command, pressed?: boolean, keysFor?: string) => (
    <Button
      variant="quiet"
      className="dc-tool"
      aria-label={name}
      title={keysFor ? `${name} (${keysFor})` : name}
      aria-pressed={pressed}
      // Only whether it can be done, and the selection stays where it is.
      disabled={state !== undefined && !command(state)}
      onMouseDown={(event) => event.preventDefault()}
      onClick={() => run(command)}
    >
      {sign}
    </Button>
  );
  const marked = (name: string, sign: ReactNode, mark: 'strong' | 'em' | 'strikethrough' | 'code', keysFor?: string) =>
    tool(name, sign, toggleMark(schema.marks[mark]), state && markActive(state, schema.marks[mark]), keysFor);
  const list = state && listKind(state);
  const parent = state?.selection.$from.parent;
  const level = parent?.type === schema.nodes.heading ? Number(parent.attrs.level) : 0;
  const style = parent?.type === schema.nodes.code_block ? 'code' : String(level);
  const levels = level > 3 ? [1, 2, 3, level] : [1, 2, 3];

  return (
    <>
      <div className="dc-bar">
        <div className="dc-toolbar" role="group" aria-label="Formatting">
          {tool('Undo', <ToolIcon name="undo" />, undo, undefined, 'Ctrl+Z')}
          {tool('Redo', <ToolIcon name="redo" />, redo, undefined, 'Ctrl+Shift+Z')}
          <span className="dc-tool__line" />
          <Select
            label="Text style"
            className="dc-style"
            value={style}
            onChange={(event) => {
              const next = event.target.value;
              const command = next === 'code' ? toggleCodeBlock : toStyle(Number(next));
              run(command);
              // After the list has given the focus back.
              setTimeout(() => view.current?.focus());
            }}
            options={[
              { value: '0', label: 'Normal text' },
              ...levels.map((one) => ({ value: String(one), label: `Heading ${one}` })),
              { value: 'code', label: 'Code block' },
            ]}
          />
          <span className="dc-tool__line" />
          {marked('Bold', <b>B</b>, 'strong', 'Ctrl+B')}
          {marked('Italic', <i>I</i>, 'em', 'Ctrl+I')}
          {marked('Strikethrough', <s>S</s>, 'strikethrough')}
          {marked('Code', <ToolIcon name="code" />, 'code', 'Ctrl+E')}
          <Button
            variant="quiet"
            className="dc-tool"
            aria-label="Link"
            title="Link"
            aria-pressed={state && linkAt(state) !== undefined}
            onMouseDown={(event) => event.preventDefault()}
            onClick={openLink}
          >
            <Icon name="link" size={18} />
          </Button>
          <span className="dc-tool__line" />
          {tool('Bullet list', <ToolIcon name="bullets" />, toggleList('bullet'), list === 'bullet')}
          {tool('Numbered list', <ToolIcon name="numbers" />, toggleList('ordered'), list === 'ordered')}
          {tool('Task list', <ToolIcon name="tasks" />, toggleList('task'), list === 'task')}
          {tool('Quote', <ToolIcon name="quote" />, toggleQuote)}
          {tool('Table', <ToolIcon name="table" />, insertTable)}
          {tool('Divider', <ToolIcon name="divider" />, insertDivider)}
        </div>
        {actions && <div className="dc-bar__actions">{actions}</div>}
        {state && isInTable(state) && (
          <div className="dc-toolbar dc-toolbar--table" role="group" aria-label="Table">
            {tool('Add row', 'Add row', addRowAfter)}
            {tool('Add column', 'Add column', addColumnAfter)}
            {tool('Delete row', 'Delete row', deleteRow)}
            {tool('Delete column', 'Delete column', deleteColumn)}
            {tool('Delete table', 'Delete table', deleteTable)}
          </div>
        )}
      </div>
      {above}
      <div className="dc-sheet">
        {children}
        <div className="dc-rich">
          <div className="dc-rich__text" ref={mount} />
          {slash && (
            <ul className="dc-slash" id={menuId} role="listbox" aria-label="Insert" style={{ top: slash.top, left: slash.left }}>
              {slash.blocks.map((block, index) => (
                <li
                  key={block.name}
                  id={`${menuId}-${index}`}
                  role="option"
                  aria-selected={index === slash.active}
                  // The focus stays in the text.
                  onMouseDown={(event) => event.preventDefault()}
                  onClick={() => insert(block)}
                >
                  {block.name}
                </li>
              ))}
            </ul>
          )}
        </div>
      </div>
      <Dialog open={link !== undefined} title="Link" onClose={() => setLink(undefined)}>
        {link && (
          <form className="pl-stack" onSubmit={submitLink}>
            <TextField
              label="Address"
              hint="A web address, or the path of a page such as /pages/pag_1."
              value={link.href}
              onChange={(event) => setLink({ ...link, href: event.target.value })}
              required
            />
            {link.needsText && (
              <TextField label="Text to show" value={link.text} onChange={(event) => setLink({ ...link, text: event.target.value })} />
            )}
            <div className="pl-actions">
              {link.exists && (
                <Button variant="quiet" onClick={() => saveLink(null)}>
                  Remove link
                </Button>
              )}
              <Button variant="secondary" onClick={() => setLink(undefined)}>
                Cancel
              </Button>
              <Button type="submit">{link.exists ? 'Change link' : 'Add link'}</Button>
            </div>
          </form>
        )}
      </Dialog>
    </>
  );
}
