/** The emoji in front of the title of a page: choose one, type any other, or take it away. */
import { useCallback, useRef, useState, type KeyboardEvent } from 'react';
import { Button, TextField, useDismiss } from '@polder/ui';

const COMMON = [
  '📄', '📘', '📝', '📋', '📌', '📎', '🗂️', '📅',
  '🚀', '⭐', '💡', '🎯', '✅', '❓', '❗', '⚠️',
  '🔥', '🚨', '🩺', '🛠️', '⚙️', '🐛', '🔒', '🔑',
  '🖥️', '🗄️', '🌐', '📦', '💳', '📊', '💬', '👥',
];

export function EmojiPicker({ value, busy, onChange }: {
  /** Empty without one. */
  value: string;
  busy?: boolean;
  onChange: (emoji: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const [other, setOther] = useState('');
  const menu = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const close = useCallback(() => setOpen(false), []);
  useDismiss(open, close, menu, button);

  function choose(emoji: string) {
    setOpen(false);
    setOther('');
    button.current?.focus();
    if (emoji !== value) onChange(emoji);
  }

  // Not a form of its own, because this is also inside the form of a page.
  function onKeyDown(event: KeyboardEvent) {
    if (event.key !== 'Enter') return;
    event.preventDefault();
    if (other.trim()) choose(other.trim());
  }

  return (
    <div className="pl-menu dc-emoji" ref={menu}>
      <button
        ref={button}
        type="button"
        className={value ? 'dc-emoji__button' : 'dc-emoji__button dc-emoji__button--none'}
        aria-label={value ? `Change emoji ${value}` : 'Add emoji'}
        aria-expanded={open}
        disabled={busy}
        onClick={() => setOpen(!open)}
      >
        {value || '🙂'}
      </button>
      {open && (
        <div className="pl-menu__panel dc-emoji__panel" role="group" aria-label="Emoji">
          <div className="dc-emoji__grid">
            {COMMON.map((emoji) => (
              <button key={emoji} type="button" aria-pressed={emoji === value} onClick={() => choose(emoji)}>
                {emoji}
              </button>
            ))}
          </div>
          <TextField
            label="Other emoji"
            hint="Type or paste one, and press Enter."
            value={other}
            onChange={(event) => setOther(event.target.value)}
            onKeyDown={onKeyDown}
          />
          {value && (
            <Button variant="quiet" onClick={() => choose('')}>
              Remove emoji
            </Button>
          )}
        </div>
      )}
    </div>
  );
}
