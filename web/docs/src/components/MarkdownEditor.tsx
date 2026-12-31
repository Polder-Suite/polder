/** A field for Markdown with buttons for the common marks, and a preview. */
import { useLayoutEffect, useRef, useState, type KeyboardEvent } from 'react';
import { Button, Tabs, TextArea } from '@polder/ui';
import { MAX_BODY } from '../data';
import { Markdown } from '../markdown';

export type Mark = 'heading' | 'bold' | 'italic' | 'list' | 'link' | 'code';

interface Marked {
  text: string;
  from: number;
  to: number;
}

/** Puts a mark around what is selected, or a word to replace. */
export function mark(text: string, from: number, to: number, what: Mark): Marked {
  const selected = text.slice(from, to);
  const wrap = (before: string, after: string, word: string): Marked => {
    const inner = selected || word;
    return {
      text: text.slice(0, from) + before + inner + after + text.slice(to),
      from: from + before.length,
      to: from + before.length + inner.length,
    };
  };
  const lines = (prefix: string): Marked => {
    const start = text.lastIndexOf('\n', from - 1) + 1;
    const end = text.indexOf('\n', Math.max(to - 1, from));
    const stop = end < 0 ? text.length : end;
    const block = text
      .slice(start, stop)
      .split('\n')
      .map((line) => prefix + line)
      .join('\n');
    return {
      text: text.slice(0, start) + block + text.slice(stop),
      from: from + prefix.length,
      to: start + block.length,
    };
  };
  switch (what) {
    case 'heading':
      return lines('## ');
    case 'list':
      return lines('- ');
    case 'bold':
      return wrap('**', '**', 'bold');
    case 'italic':
      return wrap('*', '*', 'italic');
    case 'code':
      return selected.includes('\n') ? wrap('```\n', '\n```', 'code') : wrap('`', '`', 'code');
    case 'link': {
      const word = selected || 'text';
      const result = `${text.slice(0, from)}[${word}](https://)${text.slice(to)}`;
      // The address is what comes next.
      const at = from + word.length + 3;
      return { text: result, from: at, to: at + 'https://'.length };
    }
  }
}

const BUTTONS: [Mark, string][] = [
  ['heading', 'Heading'],
  ['bold', 'Bold'],
  ['italic', 'Italic'],
  ['list', 'List'],
  ['link', 'Link'],
  ['code', 'Code'],
];

export function MarkdownEditor({ value, onChange, base }: {
  value: string;
  onChange: (value: string) => void;
  /** The path that links to a heading start with. */
  base: string;
}) {
  const [tab, setTab] = useState('Write');
  const field = useRef<HTMLTextAreaElement>(null);
  const select = useRef<{ from: number; to: number }>(undefined);

  useLayoutEffect(() => {
    if (!select.current || !field.current) return;
    field.current.focus();
    field.current.setSelectionRange(select.current.from, select.current.to);
    select.current = undefined;
  });

  function apply(what: Mark) {
    const area = field.current;
    if (!area) return;
    const next = mark(value, area.selectionStart, area.selectionEnd, what);
    select.current = next;
    onChange(next.text);
  }

  function onKeyDown(event: KeyboardEvent) {
    if (!(event.ctrlKey || event.metaKey) || event.altKey) return;
    const what = ({ b: 'bold', i: 'italic' } as const)[event.key as 'b' | 'i'];
    if (!what) return;
    event.preventDefault();
    apply(what);
  }

  return (
    <Tabs label="Text" items={['Write', 'Preview']} value={tab} onChange={setTab}>
      {tab === 'Write' ? (
        <div className="dc-editor pl-stack">
          <div className="dc-toolbar" role="group" aria-label="Formatting">
            {BUTTONS.map(([what, label]) => (
              <Button key={what} variant="secondary" onClick={() => apply(what)}>
                {label}
              </Button>
            ))}
          </div>
          <TextArea
            ref={field}
            label="Text"
            hint="Markdown."
            rows={20}
            value={value}
            onChange={(event) => onChange(event.target.value)}
            onKeyDown={onKeyDown}
            maxLength={MAX_BODY}
          />
        </div>
      ) : value.trim() ? (
        <div className="pl-panel">
          <Markdown text={value} base={base} />
        </div>
      ) : (
        <p className="pl-muted">There is no text to show.</p>
      )}
    </Tabs>
  );
}
