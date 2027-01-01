/** The actions on a page that are not used often, behind one button. */
import { useCallback, useRef, useState, type ReactNode } from 'react';
import { Button, useDismiss } from '@polder/ui';

export function MoreMenu({ children }: { children: ReactNode }) {
  const [open, setOpen] = useState(false);
  const menu = useRef<HTMLDivElement>(null);
  const close = useCallback(() => setOpen(false), []);
  const button = useRef<HTMLButtonElement>(null);
  useDismiss(open, close, menu, button);

  return (
    <div className="pl-menu" ref={menu}>
      <Button
        variant="secondary"
        icon="more"
        label="More"
        aria-expanded={open}
        onClick={(event) => {
          button.current = event.currentTarget;
          setOpen(!open);
        }}
      />
      {/* Hidden and not removed, because the dialogs that these open are part of them. */}
      <div
        className="pl-menu__panel dc-more"
        hidden={!open}
        onClick={(event) => {
          // Not for clicks in a dialog, which is elsewhere in the document.
          if (!event.currentTarget.contains(event.target as Node)) return;
          // So that closing a dialog puts the focus back on the button.
          button.current?.focus();
          close();
        }}
      >
        {children}
      </div>
    </div>
  );
}
