/** In the header: goes to another collection, and to the lists that are not about one collection. */
import { useCallback, useRef, useState } from 'react';
import {
  api,
  Button,
  Icon,
  inWorkspace,
  Link,
  MenuCount,
  navigate,
  useDismiss,
  usePath,
  useSession,
  useSharedData,
  useWorkspaces,
  type Page,
} from '@polder/ui';
import { chooseCollection, useCollections, type Collection } from '../collections';
import type { Suggestion } from '../data';
import { NewCollectionDialog } from './NewCollectionDialog';

const WAITING = '/v1/suggestions?state=open&limit=100';

/** The suggestions that wait for someone. */
function useWaiting() {
  const allowed = useSession().can('pages:read');
  const path = inWorkspace(WAITING, useWorkspaces().current);
  return useSharedData(allowed ? path : null, (signal) => api.get<Page<Suggestion>>(path, { signal }), {
    pollMs: 30_000,
  }).data;
}

export function CollectionsMenu() {
  const { can } = useSession();
  const { canMake } = useWorkspaces();
  const collections = useCollections();
  const waiting = useWaiting();
  const path = usePath();
  const [open, setOpen] = useState(false);
  const [naming, setNaming] = useState(false);
  const menu = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const close = useCallback(() => setOpen(false), []);
  useDismiss(open, close, menu, button);

  if (!can('pages:read')) return null;
  const count = waiting && <MenuCount count={waiting.items.length} more={waiting.next_cursor !== null} label="waiting" />;

  function choose(one: Collection) {
    chooseCollection(one.workspace, one.id);
    button.current?.focus();
    setOpen(false);
    navigate('/');
  }

  const other = (href: string, label: string, extra?: React.ReactNode) => (
    <Link href={href} aria-current={path === href ? 'page' : undefined} onClick={close}>
      {label}
      {extra}
    </Link>
  );

  return (
    <div className="pl-menu dc-switch" ref={menu}>
      <button ref={button} type="button" className="pl-btn pl-btn--quiet" aria-expanded={open} onClick={() => setOpen(!open)}>
        <Icon name="list" />
        <span className="dc-switch__label">Collections</span>
        {count}
        <Icon name="chevron" />
      </button>
      {open && (
        <div className="pl-menu__panel dc-switch__panel">
          {collections.all.map((one) => (
            <button key={one.id} type="button" aria-current={one.id === collections.current?.id ? 'true' : undefined} onClick={() => choose(one)}>
              {one.name}
            </button>
          ))}
          {collections.all.length > 0 && <div className="pl-menu__line" />}
          {other('/collections', 'All collections')}
          {can('pages:write') && canMake && (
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
          )}
          <div className="pl-menu__line" />
          {other('/suggestions', 'Suggestions', count)}
          {other('/runbooks', 'Runbooks')}
          {other('/archived', 'Archived pages')}
        </div>
      )}
      {naming && <NewCollectionDialog onClose={() => setNaming(false)} />}
    </div>
  );
}
