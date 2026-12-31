/** The workspaces in the menu of Docs, with the pages of the one that is open. */
import { useEffect, useRef } from 'react';
import {
  api,
  Link,
  MenuCount,
  MenuSection,
  useFolded,
  usePath,
  useSearch,
  useSession,
  useSharedData,
  type Page,
} from '@polder/ui';
import { Tree } from './components/Tree';
import { homeHref, store, STORED_SPACE, useShownSpace, useSpaces, useTree, type Suggestion } from './data';

const WAITING = '/v1/suggestions?state=open&limit=100';

/** The suggestions that wait for someone. */
export function SuggestionCount() {
  const allowed = useSession().can('pages:read');
  const found = useSharedData(allowed ? WAITING : null, (signal) => api.get<Page<Suggestion>>(WAITING, { signal }), {
    pollMs: 30_000,
  });
  if (!found.data) return null;
  return <MenuCount count={found.data.items.length} more={found.data.next_cursor !== null} label="waiting" />;
}

export function DocsMenu() {
  const spaces = useSpaces();
  const path = usePath();
  const inAddress = useSearch().get('workspace');
  const shownSpace = useShownSpace();
  const wanted = shownSpace ?? inAddress ?? store.get(STORED_SPACE);
  const current = spaces.data?.find((space) => space.key === wanted) ?? spaces.data?.[0];
  const pages = useTree(current?.key);
  const page = /^\/pages\/([^/]+)/.exec(path)?.[1];
  const { shown, more } = useFolded(spaces.data ?? [], (space) => space.key === current?.key);

  // Others change pages too, so the tree is asked again on a change of page.
  const before = useRef(path);
  useEffect(() => {
    if (before.current !== path) void pages.refetch();
    before.current = path;
  }, [path]);

  if (!spaces.data) return null;

  return (
    <MenuSection title="Workspaces">
      <ul>
        {shown.map((space) => (
          <li key={space.key}>
            <Link
              href={homeHref(space.key)}
              aria-current={space === current ? (path === '/' ? 'page' : 'true') : undefined}
            >
              {space.name}
              {space.archived && ' (archived)'}
            </Link>
            {space === current && (
              <Tree key={space.key} space={space.key} name={space.name} current={page} tree={pages} />
            )}
          </li>
        ))}
      </ul>
      {more}
    </MenuSection>
  );
}
