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
  const path = inWorkspace(WAITING, useWorkspaces().current);
  const found = useSharedData(allowed ? path : null, (signal) => api.get<Page<Suggestion>>(path, { signal }), {
    pollMs: 30_000,
  });
  if (!found.data) return null;
  return <MenuCount count={found.data.items.length} more={found.data.next_cursor !== null} label="waiting" />;
}

export function DocsMenu() {
  const allowed = useSession().can('pages:read');
  const { open, many, current, name } = useWorkspaces();
  const pages = useTree(current);
  const path = usePath();
  const page = /^\/pages\/([^/]+)/.exec(path)?.[1];

  // Others change pages too, so the tree is asked again on a change of page.
  const before = useRef(path);
  useEffect(() => {
    if (before.current !== path) void pages.refetch();
    before.current = path;
  }, [path]);

  if (!allowed) return null;
  const only = current ?? open[0]?.key ?? '';

  // While the pages load, or when they cannot, the menu just does without them.
  return (
    <MenuSection title="Pages">
      <Tree
        key={only}
        workspace={only}
        label={many && current !== null ? `Pages in ${name(current)}` : 'Pages'}
        current={page}
        items={pages.data?.items}
      />
      <Link href="/archived" className="dc-tree__archived" aria-current={path === '/archived' ? 'page' : undefined}>
        Archived pages
      </Link>
    </MenuSection>
  );
}
