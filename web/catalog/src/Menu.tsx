/** The kinds of items that there are, in the menu of Catalog. */
import { api, Link, MenuSection, useFolded, usePath, useSearch, useSession, useSharedData, type Page, inWorkspace, useWorkspaces } from '@polder/ui';
import { KINDS, type Item, type Kind } from './data';

interface InUse {
  kind: Kind;
  /** Not there when the catalog is too large to count them here. */
  count?: number;
}

const FIRST = '/v1/items?limit=200';

/** One page tells all of a small catalog. A larger one is asked about each kind it did not show. */
async function kindsInUse(workspace: string | null, signal: AbortSignal): Promise<InUse[]> {
  const first = await api.get<Page<Item>>(inWorkspace(FIRST, workspace), { signal });
  const seen = new Map<Kind, number>();
  for (const item of first.items) seen.set(item.kind, (seen.get(item.kind) ?? 0) + 1);
  const kinds = Object.keys(KINDS) as Kind[];
  if (first.next_cursor === null) {
    return kinds.filter((kind) => seen.has(kind)).map((kind) => ({ kind, count: seen.get(kind) }));
  }
  const used = await Promise.all(
    kinds.map(async (kind) => {
      if (seen.has(kind)) return true;
      const page = await api.get<Page<Item>>(inWorkspace(`/v1/items?kind=${kind}&limit=1`, workspace), { signal });
      return page.items.length > 0;
    }),
  );
  return kinds.filter((_, index) => used[index]).map((kind) => ({ kind }));
}

export function CatalogMenu() {
  const allowed = useSession().can('services:read');
  const onList = usePath() === '/items';
  const chosen = useSearch().get('kind');
  const isCurrent = ({ kind }: InUse) => onList && chosen === kind;
  const { current: workspace } = useWorkspaces();
  const found = useSharedData(
    allowed ? `catalog kinds ${workspace}` : null,
    (signal) => kindsInUse(workspace, signal),
    { pollMs: 60_000 },
  );
  const { shown, more } = useFolded(found.data ?? [], isCurrent);
  if (shown.length === 0) return null;
  return (
    <MenuSection title="Kinds">
      <ul>
        {shown.map((entry) => (
          <li key={entry.kind}>
            <Link href={`/items?kind=${entry.kind}`} aria-current={isCurrent(entry) ? 'page' : undefined}>
              {KINDS[entry.kind]}
              {entry.count !== undefined && (
                <span className="pl-side__count">
                  {entry.count}
                  <span className="pl-hidden"> {entry.count === 1 ? 'item' : 'items'}</span>
                </span>
              )}
            </Link>
          </li>
        ))}
      </ul>
      {more}
    </MenuSection>
  );
}
