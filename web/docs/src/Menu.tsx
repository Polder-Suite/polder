/** The menu of Docs: the collection you are in, and its pages. */
import { useEffect, useRef } from 'react';
import { Link, usePath, useSession, useWorkspaces } from '@polder/ui';
import { useCollections } from './collections';
import { Tree } from './components/Tree';
import { useTree } from './data';

export function DocsMenu() {
  const { can } = useSession();
  const allowed = can('pages:read');
  const { open, many, current, name, canChange } = useWorkspaces();
  const pages = useTree(current);
  const collection = useCollections().current;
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
    <section className="dc-menu" aria-label="Pages">
      {collection && (
        <Link href="/" className="dc-menu__collection" aria-current={path === '/' ? 'page' : undefined}>
          {collection.name}
        </Link>
      )}
      <Tree
        key={collection?.id ?? only}
        workspace={collection?.id ?? only}
        label={collection ? `Pages in ${collection.name}` : many && current !== null ? `Pages in ${name(current)}` : 'Pages'}
        current={page}
        // Without a collection these can be pages of several, which have no order together.
        canWrite={collection !== undefined && can('pages:write') && canChange(collection.workspace)}
        reload={pages.refetch}
        items={collection ? pages.data?.items.filter((node) => node.collection === collection.id) : pages.data?.items}
      />
    </section>
  );
}
