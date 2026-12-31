/** The shapes of the Catalog API and the loading that more than one page needs. */
import { useState } from 'react';
import { api, useData, usePeople, useSession, type Page, inWorkspace } from '@polder/ui';

export const KINDS = {
  service: 'Service',
  server: 'Server',
  cluster: 'Cluster',
  database: 'Database',
  queue: 'Queue',
  storage: 'Storage',
  domain: 'Domain',
  certificate: 'Certificate',
  vendor: 'Vendor',
  other: 'Other',
};
export type Kind = keyof typeof KINDS;

export const LIFECYCLES = { planned: 'Planned', live: 'Live', retired: 'Retired' };
export type Lifecycle = keyof typeof LIFECYCLES;

/** Each type of relation, as the item that has it and the item on the other side say it. */
export const RELATIONS = {
  runs_on: { out: 'Runs on', in: 'Runs here' },
  part_of: { out: 'Part of', in: 'Has parts' },
  needs: { out: 'Needs', in: 'Needed by' },
  stored_in: { out: 'Stored in', in: 'Stored here' },
};
export type RelationType = keyof typeof RELATIONS;

export type KnownFrom = 'declared' | 'traffic' | 'found';
export const KNOWN_FROM: Record<KnownFrom, string> = {
  declared: 'Declared',
  traffic: 'Seen in traffic',
  found: 'Found by a source',
};

export type PropertyValue = string | number | boolean;
export type Properties = Record<string, PropertyValue>;

export interface Item {
  key: string;
  workspace: string;
  name: string;
  description: string | null;
  owner: string | null;
  kind: Kind;
  properties: Properties;
  lifecycle: Lifecycle;
  /** Every source that knew this item stopped seeing it. */
  missing: boolean;
}

/** What people set. A `null` field, or a property that is not there, follows the sources. */
export interface SetByHand {
  name: string | null;
  description: string | null;
  owner: string | null;
  kind: Kind | null;
  properties: Properties;
  lifecycle: Lifecycle;
}

export interface Related {
  type: RelationType;
  /** The item on the other side. */
  item: string;
  known_from: KnownFrom;
  source: string | null;
}

export interface ItemDetail extends Item {
  set_by_hand: SetByHand;
  sources: { source: string; missing: boolean; seen_at: string }[];
  relations: Related[];
  incoming: Related[];
}

export interface Team {
  key: string;
  name: string;
  members: string[];
}

export interface Affected {
  key: string;
  workspace: string;
  kind: Kind;
  depth: number;
  owner: string | null;
  known_from: KnownFrom;
}

export interface Change {
  id: string;
  workspace: string;
  service: string;
  at: string;
  title: string;
  version: string | null;
  url: string | null;
}

export const itemPath = (key: string) => `/v1/items/${encodeURIComponent(key)}`;
export const itemHref = (key: string) => `/items/${encodeURIComponent(key)}`;

export function useTeams() {
  const allowed = useSession().can('teams:read');
  const teams = useData(allowed ? '/v1/teams' : null, (signal) => api.all<Team>('/v1/teams', { signal }));
  /** The name of a team, or its key when the name is not known. */
  const teamName = (key: string) => teams.data?.find((team) => team.key === key)?.name ?? key;
  return { teams, teamName };
}

export function usePersonName() {
  const people = usePeople();
  return { people, personName: (key: string) => people.data?.find((person) => person.key === key)?.name ?? key };
}

/** Every item that is not retired, of one workspace or of all of them. */
export function useAllItems(workspace: string | null = null) {
  const path = inWorkspace('/v1/items?limit=200', workspace);
  return useData(path, (signal) => api.all<Item>(path, { signal }));
}

/** A list that grows with `more()`. `path` runs once for every new `key`, and may hold a moment in time. */
export function usePaged<T>(key: string, path: () => string) {
  const first = useData(key, async (signal) => {
    const base = path();
    return { base, page: await api.get<Page<T>>(base, { signal }) };
  });
  const [extra, setExtra] = useState<{
    after: unknown;
    items: T[];
    cursor: string | null;
    busy: boolean;
    error?: unknown;
  }>();
  const data = first.data;
  // What was loaded after an older first page does not belong to this one.
  const rest = extra && extra.after === data ? extra : undefined;
  const items = data ? [...data.page.items, ...(rest?.items ?? [])] : [];
  const cursor = rest ? rest.cursor : (data?.page.next_cursor ?? null);

  async function more() {
    if (!data || !cursor) return;
    const before = { after: data, items: rest?.items ?? [], cursor };
    setExtra({ ...before, busy: true });
    try {
      const join = data.base.includes('?') ? '&' : '?';
      const page = await api.get<Page<T>>(`${data.base}${join}cursor=${encodeURIComponent(cursor)}`);
      setExtra({ after: data, items: [...before.items, ...page.items], cursor: page.next_cursor, busy: false });
    } catch (error) {
      setExtra({ ...before, busy: false, error });
    }
  }

  return {
    first: { ...first, data: data && items },
    hasMore: cursor !== null,
    more,
    busy: rest?.busy ?? false,
    moreError: rest?.error,
  };
}

/** Only web addresses become links. Anything else, such as `javascript:`, stays text. */
export function webAddress(url: string): string | null {
  try {
    const parsed = new URL(url);
    return parsed.protocol === 'http:' || parsed.protocol === 'https:' ? parsed.href : null;
  } catch {
    return null;
  }
}

/** Adds or removes what the person ticked, on top of what is saved now. */
export function applyTicks(saved: string[], ticks: ReadonlyMap<string, boolean>): string[] {
  const kept = saved.filter((key) => ticks.get(key) !== false);
  const added = [...ticks].filter(([key, on]) => on && !saved.includes(key)).map(([key]) => key);
  return [...kept, ...added];
}
