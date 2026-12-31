/** The tree of pages in the menu of Docs. */
import { useEffect, useRef } from 'react';
import {
  api,
  Link,
  MenuCount,
  MenuSection,
  inWorkspace,
  usePath,
  useSession,
  useSharedData,
  useWorkspaces,
  type Page,
} from '@polder/ui';
import { Tree } from './components/Tree';
import { useTree, type Suggestion } from './data';

const WAITING = '/v1/suggestions?state=open&limit=100';

/** The suggestions that wait for someone. */
export function SuggestionCount() {
  const allowed = useSession().can('pages:read');
  const path = inWorkspace(WAITING, useWorkspaces().chosen);
  const found = useSharedData(allowed ? path : null, (signal) => api.get<Page<Suggestion>>(path, { signal }), {
    pollMs: 30_000,
  });
  if (!found.data) return null;
  return <MenuCount count={found.data.items.length} more={found.data.next_cursor !== null} label="waiting" />;
}

export function DocsMenu() {
  const allowed = useSession().can('pages:read');
  const { all, open, many, chosen, name } = useWorkspaces();
  const pages = useTree(chosen);
  const path = usePath();
  const page = /^\/pages\/([^/]+)/.exec(path)?.[1];

  // Others change pages too, so the tree is asked again on a change of page.
  const before = useRef(path);
  useEffect(() => {
    if (before.current !== path) void pages.refetch();
    before.current = path;
  }, [path]);

  if (!allowed) return null;
  const items = pages.data?.items;
  // All workspaces, each with its pages. An archived one only when it still has some.
  const grouped = many && chosen === null;
  const groups = grouped
    ? all.filter((workspace) => !workspace.archived || items?.some((node) => node.workspace === workspace.key))
    : [];
  const only = chosen ?? open[0]?.key ?? '';

  // While the pages load, or when they cannot, the menu just does without them.
  return (
    <MenuSection title="Pages">
      {grouped ? (
        items &&
        groups.map((workspace) => (
          <div key={workspace.key}>
            <h3 className="dc-tree__workspace">
              {workspace.name}
              {workspace.archived && ' (archived)'}
            </h3>
            <Tree
              workspace={workspace.key}
              label={`Pages in ${workspace.name}`}
              current={page}
              items={items.filter((node) => node.workspace === workspace.key)}
            />
          </div>
        ))
      ) : (
        <Tree key={only} workspace={only} label={chosen === null ? 'Pages' : `Pages in ${name(chosen)}`} current={page} items={items} />
      )}
      <Link href="/archived" className="dc-tree__archived" aria-current={path === '/archived' ? 'page' : undefined}>
        Archived pages
      </Link>
    </MenuSection>
  );
}
