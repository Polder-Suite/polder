/** The top of the left menu when there is something to switch to: which workspace you are in. */
import { useCallback, useEffect, useId, useRef, useState, type KeyboardEvent } from 'react';
import { Avatar } from '../components/display';
import { Icon } from '../components/Icon';
import { useProductUrl } from '../products';
import { useSession } from '../session';
import { useWorkspaces } from '../workspaces';
import { useDismiss } from './useDismiss';

export function WorkspaceMenu({ onChoose }: { onChoose: (key: string) => void }) {
  const { organisation, can } = useSession();
  const { all: every, open: workspaces, current, name } = useWorkspaces();
  const archived = every.filter((one) => one.archived);
  const [showArchived, setShowArchived] = useState(false);
  const hub = useProductUrl('hub');
  const [open, setOpen] = useState(false);
  const id = useId();
  const menu = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const close = useCallback(() => setOpen(false), []);
  useDismiss(open, close, menu, button);
  const shown = current === null ? organisation.name : name(current);

  const items = () => [...(menu.current?.querySelectorAll<HTMLElement>('[role^="menuitem"]') ?? [])];
  useEffect(() => {
    if (!open) return;
    (items().find((item) => item.getAttribute('aria-checked') === 'true') ?? items()[0])?.focus();
  }, [open]);
  // Folded again the next time, unless you are in one of them.
  useEffect(() => {
    if (!open) setShowArchived(archived.some((one) => one.key === current));
  }, [open, current, archived.length]);

  function onKeyDown(event: KeyboardEvent) {
    if (event.key === 'Escape') {
      // Only this list closes, not the menu of a narrow screen around it.
      event.stopPropagation();
      button.current?.focus();
      return close();
    }
    const all = items();
    const now = all.indexOf(document.activeElement as HTMLElement);
    const next = { ArrowDown: now + 1, ArrowUp: now - 1, Home: 0, End: -1 }[event.key];
    if (next !== undefined) all.at(next % all.length)?.focus();
    // A button clicks on Space by itself, but a link does not.
    else if (event.key === ' ' && all[now]?.tagName === 'A') all[now].click();
    else return;
    event.preventDefault();
  }

  function choose(key: string) {
    button.current?.focus();
    close();
    if (key !== current) onChoose(key);
  }

  const lock = (key: string | null) =>
    every.find((one) => one.key === key)?.private && <Icon name="lock" size={14} label="Private" />;

  const choice = (key: string, label: string) => (
    <button
      key={key}
      type="button"
      role="menuitemradio"
      aria-checked={key === current}
      tabIndex={-1}
      onClick={() => choose(key)}
    >
      <span>{label}</span>
      {lock(key)}
      {key === current && <Icon name="check" size={18} />}
    </button>
  );

  return (
    <div className="pl-side__head pl-menu" ref={menu}>
      <button
        ref={button}
        type="button"
        className="pl-side__workspace"
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? id : undefined}
        onClick={() => setOpen(!open)}
        onKeyDown={(event) => {
          if (event.key !== 'ArrowDown') return;
          event.preventDefault();
          setOpen(true);
        }}
      >
        <Avatar name={shown} kind="thing" size={32} decorative />
        <span>
          {shown}
          <small>
            {organisation.name}
            {archived.some((one) => one.key === current) && ', archived'}
          </small>
        </span>
        {lock(current)}
        <span className="pl-hidden">, switch workspace</span>
        <Icon name="chevron" size={16} />
      </button>
      {open && (
        <div id={id} role="menu" aria-label="Workspaces" className="pl-menu__panel pl-menu__panel--workspaces" onKeyDown={onKeyDown}>
          {workspaces.map((one) => choice(one.key, one.name))}
          {archived.length > 0 && (
            <>
              <button
                type="button"
                role="menuitem"
                className="pl-menu__fold"
                aria-expanded={showArchived}
                tabIndex={-1}
                onClick={() => setShowArchived(!showArchived)}
              >
                <span>Archived</span>
                <Icon name="chevron" size={16} />
              </button>
              {showArchived && archived.map((one) => choice(one.key, one.name))}
            </>
          )}
          {hub && can('accounts:write') && (
            <>
              <div role="separator" className="pl-menu__line" />
              <a role="menuitem" tabIndex={-1} href={`${hub}/workspaces`} onClick={close}>
                Manage workspaces
              </a>
            </>
          )}
        </div>
      )}
    </div>
  );
}
