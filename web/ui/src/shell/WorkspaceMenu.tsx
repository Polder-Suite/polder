/** The top of the left menu when there is more than one workspace: which one is shown. */
import { useCallback, useEffect, useId, useRef, useState, type KeyboardEvent } from 'react';
import { Avatar } from '../components/display';
import { Icon } from '../components/Icon';
import { useProductUrl } from '../products';
import { useSession } from '../session';
import { useWorkspaces } from '../workspaces';
import { useDismiss } from './useDismiss';

const ALL_WORKSPACES = 'All workspaces';

export function WorkspaceMenu({ onChoose }: { onChoose: (key: string | null) => void }) {
  const { organisation, can } = useSession();
  const { open: workspaces, chosen, name } = useWorkspaces();
  const hub = useProductUrl('hub');
  const [open, setOpen] = useState(false);
  const id = useId();
  const menu = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const close = useCallback(() => setOpen(false), []);
  useDismiss(open, close, menu, button);
  const current = chosen === null ? ALL_WORKSPACES : name(chosen);

  const items = () => [...(menu.current?.querySelectorAll<HTMLElement>('[role^="menuitem"]') ?? [])];
  useEffect(() => {
    if (!open) return;
    (items().find((item) => item.getAttribute('aria-checked') === 'true') ?? items()[0])?.focus();
  }, [open]);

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

  function choose(key: string | null) {
    button.current?.focus();
    close();
    if (key !== chosen) onChoose(key);
  }

  const choice = (key: string | null, label: string) => (
    <button
      key={key ?? ''}
      type="button"
      role="menuitemradio"
      aria-checked={key === chosen}
      tabIndex={-1}
      onClick={() => choose(key)}
    >
      <span>{label}</span>
      {key === chosen && <Icon name="check" size={18} />}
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
        <Avatar name={chosen === null ? organisation.name : current} kind="thing" size={32} decorative />
        <span>
          {current}
          <small>{organisation.name}</small>
        </span>
        <span className="pl-hidden">, switch workspace</span>
        <Icon name="chevron" size={16} />
      </button>
      {open && (
        <div id={id} role="menu" aria-label="Workspaces" className="pl-menu__panel pl-menu__panel--workspaces" onKeyDown={onKeyDown}>
          {workspaces.map((one) => choice(one.key, one.name))}
          {choice(null, ALL_WORKSPACES)}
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
