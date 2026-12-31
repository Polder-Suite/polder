/** The shapes of the Work API and the loading that more than one page needs. */
import { useEffect, useRef, useState } from 'react';
import { api, ApiError, newIdempotencyKey, useData, usePeople, useSession, type Page } from '@polder/ui';

export type Group = 'todo' | 'doing' | 'done';
export type ItemType = 'task' | 'bug' | 'story';
export type Priority = 'urgent' | 'high' | 'medium' | 'low';
export type ActorKind = 'person' | 'agent' | 'service';

export interface Status {
  id: string;
  name: string;
  group: Group;
}

export interface Project {
  key: string;
  workspace: string;
  name: string;
  statuses: Status[];
  version: number;
}

export interface Item {
  key: string;
  workspace: string;
  project: string;
  type: ItemType;
  title: string;
  description: string | null;
  priority: Priority;
  assignee: string | null;
  services: string[];
  cycle: string | null;
  status: string;
  status_id: string;
  status_group: Group;
  created_by: string | null;
  created_actor: ActorKind;
  created_at: string;
  updated_at: string;
  version: number;
}

export type Saved = Item & { warnings: string[] };

export interface Cycle {
  id: string;
  project: string;
  name: string;
  goal: string | null;
  starts_on: string;
  ends_on: string;
  state: 'planned' | 'active' | 'completed';
  completed_at: string | null;
  version: number;
}

export interface Comment {
  id: string;
  text: string;
  person: string | null;
  actor: ActorKind;
  created_at: string;
}

export interface HistoryEntry {
  at: string;
  person: string | null;
  actor: ActorKind;
  kind: 'created' | 'changed' | 'moved' | 'commented' | 'deleted';
  changes: Record<string, { from: unknown; to: unknown }>;
}

export const TYPES: ItemType[] = ['task', 'bug', 'story'];
export const PRIORITIES: Priority[] = ['urgent', 'high', 'medium', 'low'];
export const TYPE_WORDS: Record<ItemType, string> = { task: 'Task', bug: 'Bug', story: 'Story' };
export const PRIORITY_WORDS: Record<Priority, string> = {
  urgent: 'Urgent',
  high: 'High',
  medium: 'Medium',
  low: 'Low',
};
export const GROUP_WORDS: Record<Group, string> = { todo: 'To do', doing: 'Doing', done: 'Done' };

export const projectPath = (key: string) => `/v1/projects/${encodeURIComponent(key)}`;
export const itemPath = (key: string) => `/v1/items/${encodeURIComponent(key)}`;
export const itemHref = (key: string) => `/items/${encodeURIComponent(key)}`;
export const etagOf = (version: number) => `"${version}"`;

/** `a, b c` becomes `['a', 'b', 'c']`. */
export const serviceList = (text: string) => text.split(/[\s,]+/).filter(Boolean);

export function useNames() {
  const allowed = useSession().can('people:read');
  const people = usePeople();
  const list = allowed ? (people.data ?? []) : [];
  const names = new Map(list.map((person) => [person.key, person.name]));
  return { people: list, name: (key: string) => names.get(key) ?? key };
}

export function useCycles(project: string | null) {
  const allowed = useSession().can('projects:read');
  const path = project && allowed ? `${projectPath(project)}/cycles` : null;
  return useData(path, (signal) => api.all<Cycle>(path!, { signal }), { pollMs: 30_000 });
}

export function formatDay(day: string): string {
  return new Date(`${day}T00:00:00Z`).toLocaleDateString('en-GB', {
    day: 'numeric',
    month: 'short',
    year: 'numeric',
    timeZone: 'UTC',
  });
}

/** How long the active cycle still runs, counting today. */
export function daysLeft(endsOn: string, now = new Date()): string {
  const today = Date.UTC(now.getFullYear(), now.getMonth(), now.getDate());
  const days = Math.round((Date.parse(`${endsOn}T00:00:00Z`) - today) / 86_400_000) + 1;
  if (days < 1) return `It ended on ${formatDay(endsOn)}.`;
  return days === 1 ? 'Ends today.' : `${days} days left.`;
}

const CHANGED = 'work:changed';

/** Tells the page on screen that something was made outside of it. */
export const announceChange = () => window.dispatchEvent(new Event(CHANGED));

export function useOnChange(reload: () => void) {
  const latest = useRef(reload);
  latest.current = reload;
  useEffect(() => {
    const listener = () => latest.current();
    window.addEventListener(CHANGED, listener);
    return () => window.removeEventListener(CHANGED, listener);
  }, []);
}

/** A list that grows with `more()`. A refresh goes back to the first page only when it changed. */
export function usePaged<T>(path: string) {
  const first = useData(path, (signal) => api.get<Page<T>>(path, { signal }));
  const [extra, setExtra] = useState<{ after: unknown; items: T[]; cursor: string | null; busy: boolean; error?: unknown }>();
  const rest = extra && extra.after === first.data ? extra : undefined;
  const items = first.data ? [...first.data.items, ...(rest?.items ?? [])] : undefined;
  const cursor = rest ? rest.cursor : (first.data?.next_cursor ?? null);

  async function more() {
    if (!first.data || !cursor) return;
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
