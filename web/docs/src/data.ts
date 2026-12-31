/** The shapes of the Docs API and the loading that more than one page needs. */
import { useEffect, useRef, useState, useSyncExternalStore } from 'react';
import { api, ApiError, newIdempotencyKey, useData, usePeople, useSession, useSharedData, type Page } from '@polder/ui';

export type Kind = 'page' | 'runbook';
export type ActorKind = 'person' | 'agent' | 'service';

/** A workspace. The screens that replace these will use that word everywhere. */
export interface Space {
  key: string;
  name: string;
  archived: boolean;
}

export interface Settings {
  workspace: string;
  agents_edit_directly: boolean;
}

export interface Summary {
  id: string;
  workspace: string;
  title: string;
  parent: string | null;
  position: number;
  kind: Kind;
  services: string[];
  revision: number;
  created_by: string | null;
  created_actor: ActorKind;
  created_at: string;
  updated_by: string | null;
  updated_actor: ActorKind;
  updated_at: string;
  archived_at: string | null;
  link: string;
}

export interface Section {
  heading: string;
  level: number;
  anchor: string;
}

export type FullPage = Summary & { body: string; sections: Section[] };

export interface TreeNode {
  id: string;
  title: string;
  kind: Kind;
  link: string;
  children: TreeNode[];
}

export interface Entry {
  revision: number;
  action: 'created' | 'changed' | 'suggestion_accepted' | 'restored' | 'archived' | 'unarchived';
  changed: string[];
  title: string;
  kind: Kind;
  services: string[];
  note: string | null;
  suggestion: string | null;
  restored_from: number | null;
  person: string | null;
  actor: ActorKind;
  at: string;
}

export type Revision = Entry & { body: string };

export interface Edit {
  find: string;
  replace: string;
}

export interface Suggestion {
  id: string;
  page: string;
  page_title: string;
  workspace: string;
  revision: number;
  edits: Edit[];
  note: string | null;
  state: 'open' | 'accepted' | 'rejected';
  person: string | null;
  actor: ActorKind;
  created_at: string;
  decided_by: string | null;
  decided_at: string | null;
  decision_note: string | null;
  accepted_revision: number | null;
  /** Only when one suggestion is read, and only while it is open. */
  applies?: boolean | null;
}

export interface Found {
  page: string;
  title: string;
  workspace: string;
  kind: Kind;
  heading: string | null;
  anchor: string | null;
  excerpt: string;
  link: string;
}

export const MAX_BODY = 100_000;

export const pagePath = (id: string) => `/v1/pages/${encodeURIComponent(id)}`;
export const pageHref = (id: string) => `/pages/${encodeURIComponent(id)}`;
export const settingsPath = (key: string) => `/v1/workspaces/${encodeURIComponent(key)}/settings`;
export const homeHref = (space: string) => `/?workspace=${encodeURIComponent(space)}`;

/** `a, b c` becomes `['a', 'b', 'c']`. */
export const serviceList = (text: string) => text.split(/[\s,]+/).filter(Boolean);

export function useNames() {
  const allowed = useSession().can('people:read');
  const people = usePeople();
  const names = new Map((allowed ? (people.data ?? []) : []).map((person) => [person.key, person.name]));
  return (key: string) => names.get(key) ?? key;
}

/** `Noor Bakker`, `an agent for Noor Bakker` or `a service`. */
export function actorName(person: string | null, actor: ActorKind, name: (key: string) => string): string {
  if (actor === 'service') return 'a service';
  if (actor === 'agent') return person ? `an agent for ${name(person)}` : 'an agent';
  return person ? name(person) : 'someone';
}

export const capital = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);

export function useSpaces() {
  return useSharedData('/v1/workspaces', (signal) => api.all<Space>('/v1/workspaces', { signal }), { pollMs: 60_000 });
}

export function useTree(space: string | undefined) {
  const { can } = useSession();
  const path = space && can('pages:read') ? `/v1/tree?workspace=${encodeURIComponent(space)}` : null;
  return useSharedData(path, (signal) => api.get<{ items: TreeNode[] }>(path!, { signal }), { pollMs: 30_000 });
}

/** The space that was chosen last, in the storage of the browser. */
export const STORED_SPACE = 'polder-docs.workspace';

/** The space of the page on screen, which the menu opens. */
let shownSpace: string | undefined;
const watchers = new Set<() => void>();

function show(space: string | undefined) {
  shownSpace = space;
  watchers.forEach((watcher) => watcher());
}

function watch(watcher: () => void) {
  watchers.add(watcher);
  return () => {
    watchers.delete(watcher);
  };
}

export function useShowSpace(space: string | undefined) {
  useEffect(() => {
    if (!space) return;
    store.set(STORED_SPACE, space);
    show(space);
    return () => show(undefined);
  }, [space]);
}

export const useShownSpace = () => useSyncExternalStore(watch, () => shownSpace);

/** One page with the ETag that a change to it needs. */
export function usePage(id: string, pollMs = 30_000) {
  const path = pagePath(id);
  return useData(path, (signal) => api.getWithETag<FullPage>(path, { signal }), { pollMs });
}

/** A list that grows with `more()`. A refresh goes back to the first page only when it changed. */
export function usePaged<T>(path: string | null) {
  const first = useData(path, (signal) => api.get<Page<T>>(path!, { signal }));
  const [extra, setExtra] = useState<{ after: unknown; items: T[]; cursor: string | null; busy: boolean; error?: unknown }>();
  const rest = extra && extra.after === first.data ? extra : undefined;
  const items = first.data ? [...first.data.items, ...(rest?.items ?? [])] : undefined;
  const cursor = rest ? rest.cursor : (first.data?.next_cursor ?? null);

  async function more() {
    if (!first.data || !cursor || !path) return;
    const before = { after: first.data, items: rest?.items ?? [], cursor };
    setExtra({ ...before, busy: true });
    try {
      const join = path.includes('?') ? '&' : '?';
      const page = await api.get<Page<T>>(`${path}${join}cursor=${encodeURIComponent(cursor)}`);
      setExtra({ after: before.after, items: [...before.items, ...page.items], cursor: page.next_cursor, busy: false });
    } catch (error) {
      setExtra({ ...before, busy: false, error });
    }
  }

  return {
    first: { ...first, data: items },
    hasMore: cursor !== null,
    more,
    busy: rest?.busy ?? false,
    moreError: rest?.error,
  };
}

/**
 * The `Idempotency-Key` for what a form sends: the same again after a lost answer
 * does it once. A refusal is stored with its key, so after one the next try gets
 * a new key.
 */
export function useAttempt() {
  const attempt = useRef({ body: '', key: '' });
  function done() {
    attempt.current = { body: '', key: '' };
  }
  return {
    key(body: unknown): string {
      const text = JSON.stringify(body);
      if (attempt.current.body !== text) attempt.current = { body: text, key: newIdempotencyKey() };
      return attempt.current.key;
    },
    done,
    failed(error: unknown) {
      if (error instanceof ApiError && error.status >= 400 && error.status < 500) done();
    },
  };
}

export const isConflict = (error: unknown) => error instanceof ApiError && error.status === 412;
export const hasCode = (error: unknown, code: string) => error instanceof ApiError && error.code === code;

const HASH_EVENTS = ['popstate', 'hashchange', 'pl:navigate'];

function onHash(change: () => void) {
  HASH_EVENTS.forEach((name) => window.addEventListener(name, change));
  return () => HASH_EVENTS.forEach((name) => window.removeEventListener(name, change));
}

/** The part of the address after `#`, readable. */
export function useHash(): string {
  return useSyncExternalStore(onHash, () => {
    const raw = window.location.hash.slice(1);
    try {
      return decodeURIComponent(raw);
    } catch {
      return raw;
    }
  });
}

/** What the browser keeps. Without storage it all lasts until the page is left. */
export const store = {
  get(key: string): string | null {
    try {
      return localStorage.getItem(key);
    } catch {
      return null;
    }
  },
  set(key: string, value: string) {
    try {
      localStorage.setItem(key, value);
    } catch {
      // Nothing to do: see above.
    }
  },
  remove(key: string) {
    try {
      localStorage.removeItem(key);
    } catch {
      // Nothing to do: see above.
    }
  },
};
