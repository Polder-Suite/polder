/**
 * What is open in other workspaces than the chosen one, so that choosing one never
 * hides that something is wrong. What has no workspace is in every list already.
 */
import { api, Banner, Link, useSession, useSharedData, useWorkspaces, type Page } from '@polder/ui';

const ALERTS = '/v1/alerts?status=open&limit=200';
const INCIDENTS = '/v1/incidents?status=open&limit=200';
/** A count stops here and says that there are more. */
const PAGES = 5;

interface Count {
  count: number;
  more: boolean;
}

async function countElsewhere(path: string, chosen: string, signal: AbortSignal): Promise<Count> {
  let count = 0;
  let cursor: string | null = null;
  let pages = 0;
  do {
    const after: string = cursor ? `&cursor=${encodeURIComponent(cursor)}` : '';
    const page: Page<{ workspace: string | null }> = await api.get(`${path}${after}`, { signal });
    count += page.items.filter((one) => one.workspace !== null && one.workspace !== chosen).length;
    cursor = page.next_cursor;
    pages += 1;
  } while (cursor && pages < PAGES);
  return { count, more: cursor !== null };
}

function useCount(path: string, allowed: boolean) {
  const { chosen } = useWorkspaces();
  return useSharedData(
    allowed && chosen !== null ? `elsewhere ${chosen} ${path}` : null,
    (signal) => countElsewhere(path, chosen!, signal),
    { pollMs: 15_000 },
  );
}

function words({ count, more }: Count, one: string, many: string) {
  if (count === 0) return `possibly more ${many}`;
  return `${count}${more ? '+' : ''} ${count === 1 && !more ? one : many}`;
}

export function Elsewhere() {
  const { can } = useSession();
  const { chosen, choose } = useWorkspaces();
  const alerts = useCount(ALERTS, can('alerts:read'));
  const incidents = useCount(INCIDENTS, can('incidents:read'));
  if (chosen === null) return null;

  const found = [
    { href: '/', data: alerts.data, one: 'open alert', many: 'open alerts' },
    { href: '/incidents', data: incidents.data, one: 'active incident', many: 'active incidents' },
  ].filter((each) => each.data && (each.data.count > 0 || each.data.more));
  if (found.length === 0) {
    const failed = alerts.error !== undefined || incidents.error !== undefined;
    return failed ? (
      <Banner tone="warning">Could not check for alerts and incidents in other workspaces.</Banner>
    ) : null;
  }

  return (
    <Banner tone="warning" title="In other workspaces:">
      {found.map((each, index) => (
        <span key={each.href}>
          {index > 0 && ' and '}
          {/* Choosing all of them first, so that the list has what was counted. */}
          <Link href={each.href} onClick={() => choose(null)}>
            {words(each.data!, each.one, each.many)}
          </Link>
        </span>
      ))}
      . {found.length > 1 ? 'These links show' : 'This link shows'} all workspaces.
    </Banner>
  );
}
