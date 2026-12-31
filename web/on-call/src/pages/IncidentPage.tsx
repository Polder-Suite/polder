import { useEffect, useRef, useState, type FormEvent } from 'react';
import {
  api,
  Avatar,
  Banner,
  Button,
  Dialog,
  ErrorState,
  Icon,
  Link,
  Loaded,
  PageHeader,
  Select,
  StatusTag,
  TextArea,
  Time,
  useData,
  useSession,
  type IconName,
  type Page,
  useOpenedWorkspace,
  ReadOnly,
  useWorkspaces,
} from '@polder/ui';
import { Announce, IncidentStatusTag, SeverityTag, STATUS_WORDS, useAttempt, useNames, when } from '../common';
import { FollowUps, Postmortem, Roles } from '../components/IncidentPanels';
import { ServiceKey } from '../components/ServiceKey';
import { AUDIENCES, PublicNotice, UpdateForm } from '../components/UpdateForm';
import { incidentSentence } from '../incidentTimeline';
import type { Audience, IncidentDetail, IncidentEntry } from '../model';

const ICONS: Record<string, IconName> = {
  triggered: 'alert',
  page_queued: 'clock',
  nobody_on_call: 'alert',
  acknowledged: 'check',
  escalated: 'bell',
  resolved: 'check',
  declared: 'half',
  update: 'chat',
  role: 'people',
  follow_up: 'list',
  follow_up_done: 'check',
  follow_up_reopened: 'list',
};

export function IncidentPage({ incidentKey }: { incidentKey: string }) {
  const path = `/v1/incidents/${encodeURIComponent(incidentKey)}`;
  const loaded = useData(
    path,
    async (signal) => {
      const [incident, timeline] = await Promise.all([
        api.get<IncidentDetail>(path, { signal }),
        api.get<Page<IncidentEntry>>(`${path}/timeline`, { signal }),
      ]);
      return { incident, entries: timeline.items };
    },
    { pollMs: 3000 },
  );
  if (loaded.data === undefined) {
    return (
      <>
        <PageHeader title={incidentKey} />
        <Loaded data={loaded}>{() => null}</Loaded>
      </>
    );
  }
  return (
    <Loaded data={loaded}>
      {({ incident, entries }) => (
        <Detail incident={incident} entries={entries} path={path} refetch={loaded.refetch} />
      )}
    </Loaded>
  );
}

function Detail({
  incident,
  entries,
  path,
  refetch,
}: {
  incident: IncidentDetail;
  entries: IncidentEntry[];
  path: string;
  refetch: () => Promise<void>;
}) {
  const session = useSession();
  const { name } = useNames();
  const { canChange } = useWorkspaces();
  const write = session.can('incidents:write') && canChange(incident.workspace);
  useOpenedWorkspace(incident.key, incident.workspace);
  const open = incident.status !== 'resolved';
  const [resolving, setResolving] = useState(false);
  const [correcting, setCorrecting] = useState<IncidentEntry>();
  const [news, setNews] = useState('');
  const count = useRef(entries.length);
  const field = useRef<HTMLTextAreaElement>(null);

  useEffect(() => {
    const latest = entries.at(-1);
    if (entries.length > count.current && latest) setNews(incidentSentence(latest, name));
    count.current = entries.length;
  }, [entries, name]);

  function correct(entry: IncidentEntry) {
    setCorrecting(entry);
    field.current?.focus();
  }

  return (
    <>
      <PageHeader
        title={incident.title}
        actions={
          write &&
          open && (
            <Button variant="secondary" onClick={() => setResolving(true)}>
              Resolve
            </Button>
          )
        }
      >
        <span className="pl-key">{incident.key}</span>, declared {when(incident.declared_at)} by{' '}
        {name(incident.declared_by)}
        {incident.declared_actor === 'agent' && ' through an agent'}.
      </PageHeader>
      <div className="pl-row">
        <SeverityTag severity={incident.severity} />
        <IncidentStatusTag status={incident.status} />
        <Link href="/incidents">All incidents</Link>
      </div>
      <ReadOnly workspace={incident.workspace} />
      <Announce>{news}</Announce>
      <State incident={incident} />
      <div className="pl-columns">
        <div className="pl-stack">
          {write && (
            <UpdateForm
              ref={field}
              path={path}
              status={incident.status}
              correcting={correcting}
              onStopCorrecting={() => setCorrecting(undefined)}
              onPosted={refetch}
            />
          )}
          <Timeline entries={entries} onCorrect={write ? correct : undefined} />
        </div>
        <aside className="pl-stack">
          <Roles incident={incident} path={path} write={write} refetch={refetch} />
          <section className="oc-panel" aria-labelledby="services">
            <h2 id="services">Services</h2>
            {incident.services.length === 0 ? (
              <p className="pl-muted">No service was named.</p>
            ) : (
              <ul className="oc-list">
                {incident.services.map((service) => (
                  <li key={service}>
                    <ServiceKey service={service} className="pl-key" />
                  </li>
                ))}
              </ul>
            )}
          </section>
          {incident.alerts.length > 0 && (
            <section className="oc-panel" aria-labelledby="alerts">
              <h2 id="alerts">Linked alerts</h2>
              <ul className="oc-list">
                {incident.alerts.map((alert) => (
                  <li key={alert.id} className="pl-row">
                    <Link className="oc-grow" href={`/alerts/${alert.id}`}>
                      {alert.title}
                    </Link>
                    {alert.status === 'resolved' ? (
                      <StatusTag tone="success">Resolved</StatusTag>
                    ) : alert.acknowledged_by ? (
                      <StatusTag tone="progress">Acknowledged by {name(alert.acknowledged_by)}</StatusTag>
                    ) : (
                      <StatusTag tone="danger">Not acknowledged</StatusTag>
                    )}
                  </li>
                ))}
              </ul>
            </section>
          )}
          <FollowUps items={incident.follow_ups} path={path} write={write} refetch={refetch} />
          <Postmortem path={path} />
        </aside>
      </div>
      <ResolveDialog open={resolving} path={path} onClose={() => setResolving(false)} onDone={refetch} />
    </>
  );
}

/** Where the incident stands. */
function State({ incident }: { incident: IncidentDetail }) {
  const { name } = useNames();
  const lead = incident.lead ? name(incident.lead) : null;
  const paging = incident.alerts.some((alert) => alert.status === 'triggered');
  let title = lead ? `${lead} leads this` : 'Nobody leads this';
  let text = `The status is ${STATUS_WORDS[incident.status].toLowerCase()}.`;
  if (incident.status === 'resolved') {
    title = 'This incident is resolved';
    const closed = incident.resolved_at ? ` ${when(incident.resolved_at)}` : '';
    text = `Closed${closed}. Updates and follow-ups can still be added.`;
  }
  return (
    <>
      <section className="oc-hero" aria-label="Where this incident stands">
        {lead && incident.status !== 'resolved' && <Avatar name={lead} size={56} decorative />}
        <div>
          <h2>{title}</h2>
          <p>{text}</p>
        </div>
      </section>
      {paging && (
        <Banner tone="warning" title="A linked alert is not acknowledged.">
          The incident does not stop its paging. Acknowledge it on the alert page.
        </Banner>
      )}
    </>
  );
}

function Timeline({
  entries,
  onCorrect,
}: {
  entries: IncidentEntry[];
  onCorrect?: (entry: IncidentEntry) => void;
}) {
  const { name } = useNames();
  const byId = new Map(entries.map((entry) => [entry.id, entry]));
  const corrected = new Map(entries.filter((entry) => entry.corrects).map((entry) => [entry.corrects, entry]));
  return (
    <section className="pl-stack" aria-labelledby="timeline">
      <h2 id="timeline">What happened</h2>
      <ol className="oc-timeline">
        {[...entries].reverse().map((entry, index) => {
          const original = entry.corrects ? byId.get(entry.corrects) : undefined;
          const later = entry.id ? corrected.get(entry.id) : undefined;
          return (
            <li key={entry.id ?? `alert ${entries.length - index}`}>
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
              <div className="oc-entry">
                <p>{incidentSentence(entry, name)}</p>
                {entry.details.text && <p className="oc-entry__text">{entry.details.text}</p>}
                {original && <p className="pl-muted">Corrects the entry of {when(original.at)}.</p>}
                {later && <p className="pl-muted">Corrected {when(later.at)}.</p>}
                {onCorrect && entry.kind === 'update' && (
                  <Button variant="quiet" onClick={() => onCorrect(entry)}>
                    Correct<span className="pl-hidden"> the entry of {when(entry.at)}</span>
                  </Button>
                )}
              </div>
            </li>
          );
        })}
      </ol>
    </section>
  );
}

function ResolveDialog({
  open,
  path,
  onClose,
  onDone,
}: {
  open: boolean;
  path: string;
  onClose: () => void;
  onDone: () => Promise<void>;
}) {
  // Kept while the dialog is closed, so that nothing typed is lost.
  const [text, setText] = useState('');
  const [audience, setAudience] = useState<Audience>('internal');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  const attempt = useAttempt();

  async function resolve(event: FormEvent) {
    event.preventDefault();
    const body = { text: text.trim(), audience };
    setBusy(true);
    setError(undefined);
    try {
      await api.post(`${path}/resolve`, body, { idempotencyKey: attempt.key(body) });
      attempt.done();
      await onDone();
      onClose();
    } catch (caught) {
      attempt.failed(caught);
      setError(caught);
      await onDone();
    }
    setBusy(false);
  }

  return (
    <Dialog open={open} title="Resolve this incident" onClose={onClose}>
      <form className="pl-stack" onSubmit={resolve}>
        {error !== undefined && <ErrorState error={error} />}
        <p>A resolved incident cannot be opened again. Updates and follow-ups can still be added.</p>
        <TextArea
          label="Why is it resolved?"
          value={text}
          onChange={(event) => setText(event.target.value)}
          maxLength={10000}
          required
        />
        <Select
          label="Audience"
          value={audience}
          onChange={(event) => setAudience(event.target.value as Audience)}
          options={AUDIENCES}
        />
        <PublicNotice audience={audience} />
        <div className="pl-actions">
          <Button variant="secondary" onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" busy={busy}>
            Resolve incident
          </Button>
        </div>
      </form>
    </Dialog>
  );
}
