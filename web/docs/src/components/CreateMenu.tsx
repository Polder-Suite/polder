/** The button in the corner, to make a page or a collection. */
import { useCallback, useRef, useState } from 'react';
import { Button, Icon, LinkButton, useDismiss, usePath } from '@polder/ui';
import { NewCollectionDialog } from './NewCollectionDialog';

export function CreateMenu({ under }: {
  /** The page that a new one goes under. */
  under?: string;
}) {
  const [open, setOpen] = useState(false);
  const [naming, setNaming] = useState(false);
  const menu = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const close = useCallback(() => setOpen(false), []);
  useDismiss(open, close, menu, button);
  // Another page was opened, so the choice has been made.
  const path = usePath();
  const [shownAt, setShownAt] = useState(path);
  if (shownAt !== path) {
    setShownAt(path);
    setOpen(false);
  }

  return (
    <div className="dc-create" ref={menu}>
      <button ref={button} type="button" className="pl-btn pl-btn--primary dc-create__button" aria-label="New" aria-expanded={open} onClick={() => setOpen(!open)}>
        <Icon name="plus" size={24} />
      </button>
      {open && (
        <div className="pl-menu__panel dc-create__panel">
          <LinkButton variant="quiet" href={under ? `/new?parent=${encodeURIComponent(under)}` : '/new'}>
            New page
          </LinkButton>
          <Button
            variant="quiet"
            onClick={() => {
              // So that closing the dialog puts the focus back on the button.
              button.current?.focus();
              setOpen(false);
              setNaming(true);
            }}
          >
            New collection
          </Button>
        </div>
      )}
      {naming && <NewCollectionDialog onClose={() => setNaming(false)} />}
    </div>
  );
}
