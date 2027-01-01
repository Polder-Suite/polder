/** The menu of Docs: the pages of the collection you are in, and the other lists under them. */
import { useEffect, useRef, type ReactNode } from 'react';
import {
  api,
  Icon,
  Link,
  MenuCount,
  MenuSection,
  navigate,
  Select,
  inWorkspace,
  usePath,
  useSession,
  useSharedData,
  useWorkspaces,
  type Page,
} from '@polder/ui';
import { chooseCollection, useCollections } from './collections';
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
  const collections = useCollections();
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
  const chosen = collections.current;

  function choose(id: string) {
    chooseCollection(only, id);
    // A page of the other collection would not be in the tree, so go to the list.
    if (path.startsWith('/pages/')) navigate('/');
  }

  const other = (href: string, icon: 'check' | 'list' | 'page', label: string, extra?: ReactNode) => (
    <Link href={href} aria-current={path === href ? 'page' : undefined}>
      <Icon name={icon} />
      {label}
      {extra}
    </Link>
  );

  // While the pages load, or when they cannot, the menu just does without them.
  return (
    <>
      <section className="dc-menu" aria-label="Pages">
        {chosen && (
          <Select
            label="Collection"
            value={chosen.id}
            onChange={(event) => choose(event.target.value)}
            options={collections.all.map((one) => ({ value: one.id, label: one.name }))}
          />
        )}
        <Tree
          key={chosen?.id ?? only}
          workspace={chosen?.id ?? only}
          label={chosen ? `Pages in ${chosen.name}` : many && current !== null ? `Pages in ${name(current)}` : 'Pages'}
          current={page}
          items={chosen ? pages.data?.items.filter((node) => node.collection === chosen.id) : pages.data?.items}
        />
        <Link href="/collections" className="dc-menu__manage" aria-current={path === '/collections' ? 'page' : undefined}>
          Manage collections
        </Link>
      </section>
      <MenuSection title={many && current !== null ? name(current) : 'More'}>
        {other('/suggestions', 'check', 'Suggestions', <SuggestionCount />)}
        {other('/runbooks', 'list', 'Runbooks')}
        {other('/archived', 'page', 'Archived pages')}
      </MenuSection>
    </>
  );
}
