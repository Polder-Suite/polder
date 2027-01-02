/** The collections of a workspace, and the one you are in. */
import { useCallback, useLayoutEffect, useState, useSyncExternalStore, type FormEvent } from 'react';
import { api, inWorkspace, useSession, useSharedData, useWorkspaces, type Page } from '@polder/ui';
import { store, useAttempt } from './data';

export interface Collection {
  id: string;
  workspace: string;
  name: string;
}

export const collectionPath = (id: string) => `/v1/collections/${encodeURIComponent(id)}`;

const CHOSEN = 'polder-docs:collection';
const storedKey = (workspace: string) => `polder-docs.collection.${workspace}`;
/** Also without storage, until the page is left. */
const chosen = new Map<string, string>();

export function chooseCollection(workspace: string, id: string) {
  chosen.set(workspace, id);
  store.set(storedKey(workspace), id);
  window.dispatchEvent(new Event(CHOSEN));
}

function subscribe(change: () => void) {
  window.addEventListener(CHOSEN, change);
  return () => window.removeEventListener(CHOSEN, change);
}

/**
 * Those of the workspace you are in, and the one that is chosen there: the one that was
 * chosen last, or else the first. There is none before the first page.
 */
export function useCollections() {
  const allowed = useSession().can('pages:read');
  const { current: workspace } = useWorkspaces();
  const path = allowed ? inWorkspace('/v1/collections', workspace) : null;
  const found = useSharedData(path, (signal) => api.get<Page<Collection>>(path!, { signal }), { pollMs: 30_000 });
  const key = workspace ?? '';
  const read = useCallback(() => chosen.get(key) ?? store.get(storedKey(key)), [key]);
  const id = useSyncExternalStore(subscribe, read);
  const all = found.data?.items ?? [];
  const current = workspace === null ? undefined : (all.find((one) => one.id === id) ?? all[0]);
  return { ...found, all, current };
}

/** The form for a new collection in the workspace you are in, which becomes the chosen one. */
export function useNewCollection(done?: () => void) {
  const { current } = useWorkspaces();
  const [text, setText] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  const attempt = useAttempt();

  async function add(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(undefined);
    const body = { ...(current !== null ? { workspace: current } : {}), name: text.trim() };
    try {
      const made = await api.post<Collection>('/v1/collections', body, { idempotencyKey: attempt.key(body) });
      attempt.done();
      chooseCollection(made.workspace, made.id);
      setText('');
      done?.();
    } catch (caught) {
      attempt.failed(caught);
      setError(caught);
    }
    setBusy(false);
  }

  return { text, setText, busy, error, add };
}

/** For a page: you go to its collection. Once per thing, so that it never fights the person. */
export function useOpenedCollection(thing: string, workspace: string | undefined, collection: string | undefined) {
  useLayoutEffect(() => {
    if (workspace && collection) chooseCollection(workspace, collection);
  }, [thing, collection]);
}
