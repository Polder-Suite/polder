/** The text as it is shown, editable. It reads and gives Markdown. */
import 'prosemirror-view/style/prosemirror.css';
import { useEffect, useId, useRef, useState, type FormEvent } from 'react';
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
import { Button, Dialog, TextField } from '@polder/ui';
import {
  insertDivider,
  insertTable,
  keys,
  linkAt,
  listKind,
  markActive,
  toggleCodeBlock,
  toggleHeading,
  toggleList,
  toggleQuote,
  typing,
} from '../editor/commands';
import { readMarkdown, schema, toMarkdown, type Read } from '../editor/format';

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
    plugins: [typing(), ...keys(), history(), tableEditing(), lastLine()],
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

export function RichText({ label, value, onChange }: {
  label: string;
  value: string;
  onChange: (value: string) => void;
}) {
  const id = useId();
  const mount = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView>(undefined);
  const read = useRef<Read>(undefined);
  /** The Markdown that the editor holds, to tell a change from outside from its own. */
  const held = useRef(value);
  const report = useRef(onChange);
  report.current = onChange;
  const [state, setState] = useState<EditorState>();
  const [link, setLink] = useState<LinkDraft>();

  useEffect(() => {
    read.current = readMarkdown(held.current);
    const editor: EditorView = new EditorView(mount.current!, {
      state: stateFor(read.current),
      attributes: {
        class: 'dc-markdown reading',
        role: 'textbox',
        'aria-multiline': 'true',
        'aria-labelledby': id,
      },
      nodeViews: { list_item: listItem },
      dispatchTransaction(transaction) {
        const next = editor.state.apply(transaction);
        editor.updateState(next);
        setState(next);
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
    return () => {
      editor.destroy();
      view.current = undefined;
    };
  }, [id]);

  // Such as a draft that is brought back, or someone else's text.
  useEffect(() => {
    if (!view.current || value === held.current) return;
    held.current = value;
    read.current = readMarkdown(value);
    view.current.updateState(stateFor(read.current));
    setState(view.current.state);
  }, [value]);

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

  const button = (text: string, command: Command, pressed?: boolean) => (
    <Button
      variant="secondary"
      aria-pressed={pressed}
      // Only whether it can be done, and the selection stays where it is.
      disabled={state !== undefined && !command(state)}
      onMouseDown={(event) => event.preventDefault()}
      onClick={() => run(command)}
    >
      {text}
    </Button>
  );
  const heading = (level: number) =>
    button(
      `Heading ${level}`,
      toggleHeading(level),
      state && state.selection.$from.parent.type === schema.nodes.heading && state.selection.$from.parent.attrs.level === level,
    );
  const marked = (text: string, name: 'strong' | 'em' | 'strikethrough' | 'code') =>
    button(text, toggleMark(schema.marks[name]), state && markActive(state, schema.marks[name]));
  const list = state && listKind(state);

  return (
    <div className="pl-field dc-rich">
      <span id={id}>{label}</span>
      <div className="dc-rich__box">
        <div className="dc-toolbar" role="group" aria-label="Formatting">
          {heading(1)}
          {heading(2)}
          {heading(3)}
          {marked('Bold', 'strong')}
          {marked('Italic', 'em')}
          {marked('Strikethrough', 'strikethrough')}
          {marked('Code', 'code')}
          <Button
            variant="secondary"
            aria-pressed={state && linkAt(state) !== undefined}
            onMouseDown={(event) => event.preventDefault()}
            onClick={openLink}
          >
            Link
          </Button>
          {button('Bullet list', toggleList('bullet'), list === 'bullet')}
          {button('Numbered list', toggleList('ordered'), list === 'ordered')}
          {button('Task list', toggleList('task'), list === 'task')}
          {button('Quote', toggleQuote)}
          {button('Code block', toggleCodeBlock, state?.selection.$from.parent.type === schema.nodes.code_block)}
          {button('Divider', insertDivider)}
          {state && isInTable(state) ? (
            <>
              {button('Add row', addRowAfter)}
              {button('Add column', addColumnAfter)}
              {button('Delete row', deleteRow)}
              {button('Delete column', deleteColumn)}
              {button('Delete table', deleteTable)}
            </>
          ) : (
            button('Table', insertTable)
          )}
          {button('Undo', undo)}
          {button('Redo', redo)}
        </div>
        <div className="dc-rich__text" ref={mount} />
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
    </div>
  );
}
