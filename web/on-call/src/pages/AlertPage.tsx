import { useEffect, useRef, useState } from 'react';
import {
  api,
  Avatar,
  Banner,
  Button,
  Dialog,
  ErrorState,
  formatTime,
  Icon,
  Link,
  LinkButton,
  Loaded,
  PageHeader,
  StatusTag,
  Time,
  useData,
  useSession,
  type IconName,
  type Page,
  useOpenedWorkspace,
  ReadOnly,
  useWorkspaces,
} from '@polder/ui';
import { Announce, SeverityTag, useNames, useNow, when } from '../common';
import { DeclareDialog } from '../components/DeclareDialog';
import { ServiceKey } from '../components/ServiceKey';
import type { Alert, Entry, Incident } from '../model';
import { sentence } from '../timeline';

const ICONS: Record<string, IconName> = {
  triggered: 'alert',
  page_queued: 'clock',
  nobody_on_call: 'alert',
  acknowledged: 'check',
  escalated: 'bell',
  resolved: 'check',
};

export function AlertPage({ id }: { id: string }) {
  const path = `/v1/alerts/${encodeURIComponent(id)}`;
  const loaded = useData(
    path,
    async (signal) => {
      const [alert, timeline] = await Promise.all([
        api.get<Alert>(path, { signal }),
        api.get<Page<Entry>>(`${path}/timeline`, { signal }),
      ]);
      return { alert, entries: timeline.items };
    },
    { pollMs: 3000 },
  );
  if (loaded.data === undefined) {
    return (
      <>
        <PageHeader title="Alert" />
        <Loaded data={loaded}>{() => null}</Loaded>
      </>
    );
  }
  return (
    <Loaded data={loaded}>
      {({ alert, entries }) => <Detail alert={alert} entries={entries} path={path} refetch={loaded.refetch} />}
    </Loaded>
  );
}

function Detail({
  alert,
  entries,
  path,
  refetch,
}: {
  alert: Alert;
  entries: Entry[];
  path: string;
  refetch: () => Promise<void>;
}) {
  const session = useSession();
  const { name } = useNames();
  useOpenedWorkspace(alert.id, alert.workspace);
  const [busy, setBusy] = useState<string>();
  const [error, setError] = useState<unknown>();
  const [takenBy, setTakenBy] = useState<string>();
  const [confirming, setConfirming] = useState(false);
  const [news, setNews] = useState('');
  const count = useRef(entries.length);
  const holder = alert.acknowledged_by ? name(alert.acknowledged_by) : null;
  const { canChange, canMake } = useWorkspaces();
  const member = canChange(alert.workspace);
  // Whoever was paged can handle the alert without being a member. The server decides.
  const paged = entries.some((entry) => entry.kind === 'page_queued' && entry.person === session.person.key);
  const write = session.can('alerts:write') && (member || paged);
  const [declaring, setDeclaring] = useState(false);
  // The open incident of this alert, or else the last one.
  const incidents = useData(
    session.can('incidents:read') ? `incidents of ${alert.id}` : null,
    (signal) => api.get<Page<Incident>>(`/v1/incidents?alert=${encodeURIComponent(alert.id)}`, { signal }),
    { pollMs: 3000 },
  ).data?.items;
  const incident = incidents?.find((item) => item.status !== 'resolved') ?? incidents?.[0];
  const openIncident = incident !== undefined && incident.status !== 'resolved';
  // The incident goes to the workspace of the alert, which is only left out for whoever
  // was paged and is not in it.
  const declare =
    session.can('incidents:write') && !openIncident && alert.workspace !== null && member && canMake;

  useEffect(() => {
    const latest = entries.at(-1);
    if (entries.length > count.current && latest) setNews(sentence(latest, name));
    count.current = entries.length;
  }, [entries, name]);

  async function act(action: 'acknowledge' | 'escalate' | 'resolve') {
    setBusy(action);
    setError(undefined);
    setTakenBy(undefined);
    try {
      const after = await api.post<Alert>(`${path}/${action}`);
      if (action === 'acknowledge' && after.acknowledged_by !== session.person.key) {
        setTakenBy(after.acknowledged_by ?? '');
      }
    } catch (caught) {
      setError(caught);
    }
    await refetch();
    setBusy(undefined);
    setConfirming(false);
  }

  return (
    <>
      <PageHeader
        title={alert.title}
        actions={
          <div className="pl-row">
            {incident && (
              <LinkButton variant="secondary" href={`/incidents/${incident.key}`}>
                Open {incident.key}
              </LinkButton>
            )}
            {declare && (
              <Button variant="secondary" onClick={() => setDeclaring(true)}>
                Declare incident
              </Button>
            )}
            {write && alert.status !== 'resolved' && (
              <>
              {alert.status === 'triggered' && (
                <Button onClick={() => void act('acknowledge')} busy={busy === 'acknowledge'}>
                  Acknowledge
                </Button>
              )}
              {alert.status === 'triggered' && alert.next_step_at && (
                <Button variant="secondary" onClick={() => setConfirming(true)}>
                  Page the next person now
                </Button>
              )}
              <Button variant="secondary" onClick={() => void act('resolve')} busy={busy === 'resolve'}>
                Resolve
              </Button>
              </>
            )}
          </div>
        }
      >
        On <ServiceKey service={alert.service} className="pl-key" /> since {when(alert.triggered_at)}.
        {alert.event_count > 1 && ` ${alert.event_count} events were grouped into this alert.`}
      </PageHeader>
      <div className="pl-row">
        <SeverityTag severity={alert.severity} />
        {alert.status === 'resolved' ? (
          <StatusTag tone="success">Resolved</StatusTag>
        ) : holder ? (
          <StatusTag tone="progress">Acknowledged by {holder}</StatusTag>
        ) : (
          <StatusTag tone="danger">Not acknowledged</StatusTag>
        )}
        <Link href="/">All alerts</Link>
      </div>
      {!paged && <ReadOnly workspace={alert.workspace} />}
      <Announce>{news}</Announce>
      {error !== undefined && <ErrorState error={error} />}
      {takenBy !== undefined && (
        <Banner title={`${name(takenBy)} got this alert first.`}>You do not need to do anything.</Banner>
      )}
      <Who alert={alert} entries={entries} holder={holder} />
      <div className="pl-columns">
        <section className="pl-stack" aria-labelledby="timeline">
          <h2 id="timeline">What happened</h2>
          <ol className="oc-timeline">
            {[...entries].reverse().map((entry, index) => (
              <li key={entries.length - index}>
                <span className="oc-timeline__time">
                  <Time value={entry.at} />
                </span>
                {entry.person ? (
                  <Avatar name={name(entry.person)} decorative />
                ) : (
                  <span className="oc-timeline__icon">
                    <Icon name={ICONS[entry.kind] ?? 'dot'} />
                  </span>
                )}
                <p>{sentence(entry, name)}</p>
              </li>
            ))}
          </ol>
        </section>
        <aside className="pl-stack">
          <Details details={alert.details} />
          <Links links={alert.links} />
        </aside>
      </div>
      <DeclareDialog open={declaring} alert={alert} onClose={() => setDeclaring(false)} />
      <Dialog open={confirming} title="Page the next person now?" onClose={() => setConfirming(false)}>
        <div className="pl-stack">
          <p>
            This skips the wait and queues the page for the next step in the policy. Nothing is sent to a phone
            yet, so contact that person yourself.
          </p>
          <div className="pl-actions">
            <Button variant="secondary" onClick={() => setConfirming(false)}>
              Cancel
            </Button>
            <Button onClick={() => void act('escalate')} busy={busy === 'escalate'}>
              Page now
            </Button>
          </div>
        </div>
      </Dialog>
    </>
  );
}

function countdown(ms: number) {
  const seconds = Math.ceil(ms / 1000);
  const hours = Math.floor(seconds / 3600);
  const minutes = Math.floor((seconds % 3600) / 60);
  if (hours) return `${hours} h ${minutes} min`;
  return minutes ? `${minutes} min ${seconds % 60} s` : `${seconds} s`;
}

/** Who has the alert, or what happens next. */
function Who({ alert, entries, holder }: { alert: Alert; entries: Entry[]; holder: string | null }) {
  const now = useNow();
  const paged = entries.some((entry) => entry.kind === 'page_queued' || entry.kind === 'nobody_on_call');
  let title: string;
  let text: string;
  if (alert.status === 'resolved') {
    title = 'This alert is resolved';
    const closed = alert.resolved_at ? ` ${when(alert.resolved_at)}` : '';
    text = `Closed${closed}.${holder ? ` ${holder} had acknowledged it.` : ''}`;
  } else if (holder) {
    title = `${holder} has it`;
    text = `Acknowledged ${when(alert.acknowledged_at!)}. Nobody else is paged.`;
  } else if (!alert.next_step_at) {
    title = 'Nobody has it, and nobody else will be paged';
    text = paged
      ? 'Everyone in the escalation policy was tried. Contact someone directly.'
      : 'There was no escalation policy for this service when the alert came in. Contact someone directly.';
  } else {
    const wait = new Date(alert.next_step_at).getTime() - now.getTime();
    title = 'Nobody has it yet';
    text =
      wait > 0
        ? `The next page is in ${countdown(wait)}, at ${formatTime(alert.next_step_at)}.`
        : 'The next page is due now.';
  }
  return (
    <section className="oc-hero" aria-label="Who has this alert">
      {holder && <Avatar name={holder} size={56} decorative />}
      <div>
        <h2>{title}</h2>
        <p>{text}</p>
      </div>
    </section>
  );
}

function isPlain(value: unknown) {
  return value === null || ['string', 'number', 'boolean'].includes(typeof value);
}

function Details({ details }: { details: unknown }) {
  const empty =
    details === null || (typeof details === 'object' && Object.keys(details as object).length === 0);
  const flat =
    typeof details === 'object' && details !== null && !Array.isArray(details) && Object.values(details).every(isPlain);
  return (
    <section className="oc-panel" aria-labelledby="details">
      <h2 id="details">Details</h2>
      {empty ? (
        <p className="pl-muted">The tool sent no details.</p>
      ) : flat ? (
        <dl className="oc-facts">
          {Object.entries(details as Record<string, unknown>).map(([key, value]) => (
            <div key={key}>
              <dt>{key}</dt>
              <dd>{String(value)}</dd>
            </div>
          ))}
        </dl>
      ) : (
        <pre className="oc-json" tabIndex={0}>
          {JSON.stringify(details, null, 2)}
        </pre>
      )}
    </section>
  );
}

/** Links come from outside, so only web addresses become links. */
function safeHref(link: string): string | null {
  if (!/^https?:\/\//i.test(link)) return null;
  try {
    return new URL(link).href;
  } catch {
    return null;
  }
}

function Links({ links }: { links: string[] }) {
  if (links.length === 0) return null;
  return (
    <section className="oc-panel" aria-labelledby="links">
      <h2 id="links">Links</h2>
      <ul className="oc-list">
        {links.map((link, index) => {
          const href = safeHref(link);
          return (
            <li key={index}>
              {href ? (
                <a href={href} target="_blank" rel="noopener noreferrer">
                  {link}
                </a>
              ) : (
                <span>{link}</span>
              )}
            </li>
          );
        })}
      </ul>
    </section>
  );
}

