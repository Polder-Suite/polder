import { useRef, useState } from 'react';
import {
  api,
  Button,
  EmptyState,
  Link,
  Loaded,
  navigate,
  PageHeader,
  Tabs,
  useData,
  useSearch,
  useSession,
  type Page,
  inWorkspace,
  useWorkspaces,
  WorkspaceName,
} from '@polder/ui';
import { IncidentStatusTag, SeverityTag, useNames, when } from '../common';
import { DeclareDialog } from '../components/DeclareDialog';
import { Elsewhere } from '../components/Elsewhere';
import type { Incident } from '../model';

const FILTERS = [
  { value: 'open', label: 'Open', href: '/incidents' },
  { value: 'resolved', label: 'Resolved', href: '/incidents?status=resolved' },
];

export function IncidentsPage() {
  const status = useSearch().get('status') === 'resolved' ? 'resolved' : 'open';
  const session = useSession();
  const [declaring, setDeclaring] = useState(false);
  const { chosen } = useWorkspaces();
  return (
    <>
      <PageHeader
        title="Incidents"
        actions={
          session.can('incidents:write') && <Button onClick={() => setDeclaring(true)}>Declare incident</Button>
        }
      >
        Serious problems that people are working on together, and earlier ones.
      </PageHeader>
      <Elsewhere />
      <Tabs
        label="Status"
        items={FILTERS.map((filter) => filter.label)}
        value={FILTERS.find((filter) => filter.value === status)!.label}
        onChange={(label) => navigate(FILTERS.find((filter) => filter.label === label)!.href)}
      >
        <IncidentList key={`${status} ${chosen}`} status={status} />
      </Tabs>
      <DeclareDialog open={declaring} onClose={() => setDeclaring(false)} />
    </>
  );
}

function IncidentList({ status }: { status: string }) {
  const { name } = useNames();
  const { chosen } = useWorkspaces();
  // How many pages are shown. Each refresh loads them all again.
  const wanted = useRef(1);
  const [loadingMore, setLoadingMore] = useState(false);
  const list = useData(
    `incidents ${status} ${chosen}`,
    async (signal) => {
      const items: Incident[] = [];
      let cursor: string | null = null;
      let pages = 0;
      do {
        const query: string = cursor ? `&cursor=${encodeURIComponent(cursor)}` : '';
        const path = `${inWorkspace(`/v1/incidents?status=${status}`, chosen)}${query}`;
        const page: Page<Incident> = await api.get<Page<Incident>>(path, { signal });
        items.push(...page.items);
        cursor = page.next_cursor;
        pages += 1;
      } while (cursor && pages < wanted.current);
      return { items, more: cursor !== null };
    },
    { pollMs: 5000 },
  );

  async function more() {
    wanted.current += 1;
    setLoadingMore(true);
    await list.refetch();
    setLoadingMore(false);
  }

  return (
    <Loaded data={list}>
      {({ items, more: hasMore }) =>
        items.length === 0 ? (
          <EmptyState title={status === 'open' ? 'No open incidents' : 'No resolved incidents'}>
            {status === 'open' && 'Declare one here, or from an alert.'}
          </EmptyState>
        ) : (
          <>
            <ul className="oc-alerts" aria-label="Incidents">
              {items.map((incident) => (
                <li key={incident.key} className="pl-alert">
                  <SeverityTag severity={incident.severity} />
                  <div className="pl-alert__main">
                    <strong>
                      <Link href={`/incidents/${incident.key}`}>{incident.title}</Link>
                    </strong>
                    <span>
                      {[
                        incident.key,
                        incident.services.join(', '),
                        `declared ${when(incident.declared_at)}`,
                        incident.lead && `lead ${name(incident.lead)}`,
                      ]
                        .filter(Boolean)
                        .join(' · ')}
                    </span>{' '}
                    <WorkspaceName workspace={incident.workspace} />
                  </div>
                  <IncidentStatusTag status={incident.status} />
                </li>
              ))}
            </ul>
            {hasMore && (
              <div className="pl-row">
                <Button variant="secondary" busy={loadingMore} onClick={() => void more()}>
                  Load more
                </Button>
              </div>
            )}
          </>
        )
      }
    </Loaded>
  );
}
