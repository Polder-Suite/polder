import { useEffect, useRef, useState, type FormEvent } from 'react';
import {
  AlertRow,
  api,
  Avatar,
  Button,
  EmptyState,
  ErrorState,
  formatDateTime,
  Link,
  LinkButton,
  Loaded,
  navigate,
  PageHeader,
  Tabs,
  TextField,
  useData,
  useSearch,
  useSession,
  Banner,
  type Page,
} from '@polder/ui';
import { Announce, useNames, when } from '../common';
import { ServiceKey } from '../components/ServiceKey';
import { TestAlertDialog } from '../components/TestAlertDialog';
import type { Alert, ListedPolicy, Schedule } from '../model';

const POLL_MS = 5000;
const FILTERS = [
  { value: 'open', label: 'Open' },
  { value: 'acknowledged', label: 'Acknowledged' },
  { value: 'resolved', label: 'Resolved' },
  { value: 'all', label: 'All' },
];
const RANK = { triggered: 0, acknowledged: 1, resolved: 2 };

function alertsHref(status: string, service: string) {
  const query = new URLSearchParams();
  if (status !== 'open') query.set('status', status);
  if (service) query.set('service', service);
  return query.size ? `/?${query}` : '/';
}

export function AlertsPage() {
  const search = useSearch();
  const status = FILTERS.find((filter) => filter.value === search.get('status'))?.value ?? 'open';
  const service = search.get('service') ?? '';
  const session = useSession();
  const [testing, setTesting] = useState(false);
  // Changes after a test alert, so that the list and the first steps load again.
  const [sent, setSent] = useState(0);
  const policies = useData(session.can('policies:read') ? '/v1/escalation-policies' : null, (signal) =>
    api.all<ListedPolicy>('/v1/escalation-policies', { signal }),
  );
  const services = [...new Set((policies.data ?? []).flatMap((policy) => policy.services))].sort();
  const test = session.can('events:write') && (
    <Button variant="secondary" icon="bell" onClick={() => setTesting(true)}>
      Send a test alert
    </Button>
  );

  return (
    <>
      <PageHeader title="Alerts" actions={test}>
        What needs someone now, and what happened before.
      </PageHeader>
      <FirstSteps key={sent} onTest={() => setTesting(true)} />
      <div className="pl-columns">
        <div className="pl-stack">
          <Tabs
            label="Status"
            items={FILTERS.map((filter) => filter.label)}
            value={FILTERS.find((filter) => filter.value === status)!.label}
            onChange={(label) =>
              navigate(alertsHref(FILTERS.find((filter) => filter.label === label)!.value, service))
            }
          >
            <div className="pl-stack">
              <ServiceFilter key={service} status={status} service={service} services={services} />
              <AlertList key={`${status} ${service} ${sent}`} status={status} service={service} />
            </div>
          </Tabs>
        </div>
        {session.can('schedules:read') ? <OnCallNow /> : <div />}
      </div>
      <TestAlertDialog
        open={testing}
        services={services}
        onClose={() => setTesting(false)}
        onSent={() => setSent((count) => count + 1)}
      />
    </>
  );
}

function ServiceFilter({ status, service, services }: { status: string; service: string; services: string[] }) {
  const [typed, setTyped] = useState(service);
  function apply(event: FormEvent) {
    event.preventDefault();
    navigate(alertsHref(status, typed.trim()));
  }
  return (
    <form className="oc-filter" onSubmit={apply} role="search" aria-label="Filter alerts">
      <TextField
        label="Service"
        value={typed}
        onChange={(event) => setTyped(event.target.value)}
        list="alert-services"
        placeholder="All services"
        autoCapitalize="none"
      />
      <datalist id="alert-services">
        {services.map((key) => (
          <option key={key} value={key} />
        ))}
      </datalist>
      <Button type="submit" variant="secondary">
        Filter
      </Button>
      {service && (
        <Button variant="quiet" onClick={() => navigate(alertsHref(status, ''))}>
          Show all services
        </Button>
      )}
    </form>
  );
}

function AlertList({ status, service }: { status: string; service: string }) {
  const session = useSession();
  const { name } = useNames();
  // How many pages are shown. Each refresh loads them all again.
  const wanted = useRef(1);
  const [loadingMore, setLoadingMore] = useState(false);
  const [taking, setTaking] = useState<string>();
  const [error, setError] = useState<unknown>();
  const [taken, setTaken] = useState<Alert>();
  const [news, setNews] = useState('');
  const seen = useRef<Set<string>>(undefined);

  const list = useData(
    `alerts ${status} ${service}`,
    async (signal) => {
      const items: Alert[] = [];
      let cursor: string | null = null;
      let pages = 0;
      do {
        const query = new URLSearchParams();
        if (status !== 'all') query.set('status', status);
        if (service) query.set('service', service);
        if (cursor) query.set('cursor', cursor);
        const page: Page<Alert> = await api.get<Page<Alert>>(`/v1/alerts${query.size ? `?${query}` : ''}`, { signal });
        items.push(...page.items);
        cursor = page.next_cursor;
        pages += 1;
      } while (cursor && pages < wanted.current);
      return { items, more: cursor !== null };
    },
    { pollMs: POLL_MS },
  );

  useEffect(() => {
    if (!list.data) return;
    const before = seen.current;
    seen.current = new Set(list.data.items.map((alert) => alert.id));
    if (!before) return;
    // Older alerts that "Load more" adds are not triggered after the newest one seen.
    const newest = [...before].sort().at(-1) ?? '';
    const added = list.data.items.filter((alert) => alert.status === 'triggered' && alert.id > newest);
    if (added.length === 1) setNews(`New alert: ${added[0]!.title} on ${added[0]!.service}.`);
    else if (added.length > 1) setNews(`${added.length} new alerts.`);
  }, [list.data]);

  async function acknowledge(alert: Alert) {
    setTaking(alert.id);
    setError(undefined);
    setTaken(undefined);
    try {
      const after = await api.post<Alert>(`/v1/alerts/${encodeURIComponent(alert.id)}/acknowledge`);
      if (after.acknowledged_by !== session.person.key) setTaken(after);
      else setNews(`You acknowledged ${after.title}.`);
    } catch (caught) {
      setError(caught);
    }
    await list.refetch();
    setTaking(undefined);
  }

  async function more() {
    wanted.current += 1;
    setLoadingMore(true);
    await list.refetch();
    setLoadingMore(false);
  }

  return (
    <div className="pl-stack">
      <Announce>{news}</Announce>
      {error !== undefined && <ErrorState error={error} />}
      {taken && (
        <Banner title={`${name(taken.acknowledged_by ?? '')} got this alert first.`}>
          {taken.title}. You do not need to do anything.
        </Banner>
      )}
      <Loaded data={list}>
        {({ items, more: hasMore }) =>
          items.length === 0 ? (
            <Nothing status={status} service={service} />
          ) : (
            <>
              <ul className="oc-alerts" aria-label="Alerts">
                {[...items]
                  .sort((a, b) => RANK[a.status] - RANK[b.status])
                  .map((alert) => (
                    <li key={alert.id}>
                      <AlertRow
                        severity={alert.severity}
                        title={alert.title}
                        service={<ServiceKey service={alert.service} />}
                        time={formatDateTime(alert.triggered_at)}
                        href={`/alerts/${alert.id}`}
                        resolved={alert.status === 'resolved'}
                        acknowledgedBy={alert.acknowledged_by ? name(alert.acknowledged_by) : undefined}
                        onAcknowledge={
                          session.can('alerts:write') && alert.status === 'triggered'
                            ? () => void acknowledge(alert)
                            : undefined
                        }
                        busy={taking === alert.id}
                      />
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
    </div>
  );
}

function Nothing({ status, service }: { status: string; service: string }) {
  const where = service ? ` for ${service}` : '';
  if (status === 'open') {
    return <EmptyState title="Nothing is wrong">There are no open alerts{where}.</EmptyState>;
  }
  const what = status === 'all' ? 'alerts' : `${status} alerts`;
  return <EmptyState title={`There are no ${what}${where}`} />;
}

function OnCallNow() {
  const { name } = useNames();
  const schedules = useData(
    '/v1/schedules',
    (signal) => api.all<Schedule>('/v1/schedules', { signal }),
    { pollMs: 60_000 },
  );
  return (
    <section className="oc-panel" aria-labelledby="on-call-now">
      <h2 id="on-call-now">On call now</h2>
      <Loaded data={schedules}>
        {(items) =>
          items.length === 0 ? (
            <p className="pl-muted">There are no schedules yet.</p>
          ) : (
            <ul className="oc-list">
              {items.map((schedule) => (
                <li key={schedule.id} className="oc-who">
                  <Avatar name={schedule.now ? name(schedule.now.person) : '?'} size={36} decorative />
                  <span>
                    <strong>{schedule.now ? name(schedule.now.person) : 'Nobody'}</strong>
                    <br />
                    <Link href={`/schedules/${schedule.id}`}>{schedule.name}</Link>
                    {schedule.now?.until && (
                      <span className="pl-muted">, until {when(schedule.now.until)}</span>
                    )}
                  </span>
                </li>
              ))}
            </ul>
          )
        }
      </Loaded>
    </section>
  );
}

/** What is still missing before an alert reaches someone. */
function FirstSteps({ onTest }: { onTest: () => void }) {
  const session = useSession();
  const state = useData(session.can('policies:read') ? 'first-steps' : null, async (signal) => {
    const [policies, alerts, people, schedules] = await Promise.all([
      api.all<ListedPolicy>('/v1/escalation-policies', { signal }),
      api.get<Page<Alert>>('/v1/alerts?limit=1', { signal }),
      session.can('people:read') ? api.all('/v1/people', { signal }) : [],
      session.can('schedules:read') ? api.all('/v1/schedules', { signal }) : [],
    ]);
    return { policies: policies.length, alerts: alerts.items.length, people: people.length, schedules: schedules.length };
  });
  const found = state.data;
  if (!found || (found.policies > 0 && found.alerts > 0)) return null;
  const setUp = found.policies === 0;

  return (
    <section className="oc-steps" aria-labelledby="first-steps">
      <h2 id="first-steps">{setUp ? 'Nobody gets paged yet' : 'Try it out'}</h2>
      <p>
        {setUp
          ? 'An alert reaches someone when there is an escalation policy. These are the steps.'
          : 'Send a test alert to see who gets it.'}
      </p>
      <ol>
        {setUp && found.people < 2 && (
          <li>
            <span>Add the people who take turns.</span>
            <LinkButton variant="secondary" href="/people">
              Add people
            </LinkButton>
          </li>
        )}
        {setUp && found.schedules === 0 && (
          <li>
            <span>Make a schedule, so that someone is on call.</span>
            {session.can('schedules:write') && (
              <LinkButton variant="secondary" href="/schedules?new">
                Make a schedule
              </LinkButton>
            )}
          </li>
        )}
        {setUp && (
          <li>
            <span>Make an escalation policy: who is paged, and when.</span>
            {session.can('policies:write') && (
              <LinkButton variant="secondary" href="/policies?new">
                Make a policy
              </LinkButton>
            )}
          </li>
        )}
        {found.alerts === 0 && (
          <li>
            <span>Send a test alert.</span>
            {session.can('events:write') && (
              <Button variant="secondary" onClick={onTest}>
                Send test alert now
              </Button>
            )}
          </li>
        )}
      </ol>
    </section>
  );
}
