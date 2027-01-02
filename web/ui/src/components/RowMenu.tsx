/** What can be done with one thing in a list, behind a button with three dots. */
import { useCallback, useEffect, useId, useRef, useState, type KeyboardEvent } from 'react';
import { useDismiss } from '../shell/useDismiss';
import { Button } from './Button';

export interface RowAction {
  label: string;
  onSelect: () => void;
  /** For what cannot be undone, or takes something away. */
  danger?: boolean;
}

export interface RowMenuProps {
  /** What the actions are for, such as the name of a person. */
  of: string;
  actions: RowAction[];
  /** While an action runs. The button keeps the focus and does nothing. */
  busy?: boolean;
}

export function RowMenu({ of, actions, busy }: RowMenuProps) {
  const [open, setOpen] = useState(false);
  const id = useId();
  const menu = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const close = useCallback(() => setOpen(false), []);
  useDismiss(open, close, menu, button);

  const items = () => [...(menu.current?.querySelectorAll<HTMLElement>('[role="menuitem"]') ?? [])];
  useEffect(() => {
    if (open) items()[0]?.focus();
  }, [open]);

  function onKeyDown(event: KeyboardEvent) {
    const all = items();
    const now = all.indexOf(document.activeElement as HTMLElement);
    const next = { ArrowDown: now + 1, ArrowUp: now - 1, Home: 0, End: -1 }[event.key];
    if (next === undefined) return;
    event.preventDefault();
    all.at(next % all.length)?.focus();
  }

  return (
    <div className="pl-menu" ref={menu}>
      <Button
        ref={button}
        variant="quiet"
        icon="more"
        label={`Actions for ${of}`}
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? id : undefined}
        aria-busy={busy || undefined}
        onClick={() => !busy && setOpen(!open)}
        onKeyDown={(event) => {
          if (event.key !== 'ArrowDown' || busy) return;
          event.preventDefault();
          setOpen(true);
        }}
      />
      {open && (
        <div
          id={id}
          role="menu"
          aria-label={`Actions for ${of}`}
          className="pl-menu__panel pl-rowmenu"
          onKeyDown={onKeyDown}
        >
          {actions.map(({ label, onSelect, danger }) => (
            <button
              key={label}
              type="button"
              role="menuitem"
              tabIndex={-1}
              className={danger ? 'pl-rowmenu__danger' : undefined}
              onClick={() => {
                // First, so that a dialog gives the focus back to the button.
                button.current?.focus();
                close();
                onSelect();
              }}
            >
              {label}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
