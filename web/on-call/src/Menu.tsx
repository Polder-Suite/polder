/** What On-call shows in the menu: what is broken now, and who is on call. */
import { api, Link, MenuCount, MenuSection, useFolded, usePath, useSession, useSharedData, type Page, inWorkspace, useWorkspaces, WorkspaceName } from '@polder/ui';
import { useNames, useSchedules, when } from './common';
import type { Alert, Incident } from './model';

const NOT_TAKEN = '/v1/alerts?status=triggered&limit=200';
const ACTIVE = '/v1/incidents?status=open&limit=6';

/** The open alerts that nobody took. */
export function AlertCount() {
  const allowed = useSession().can('alerts:read');
  const path = inWorkspace(NOT_TAKEN, useWorkspaces().chosen);
  const found = useSharedData(allowed ? path : null, (signal) => api.get<Page<Alert>>(path, { signal }), {
    pollMs: 5000,
  });
  if (!found.data) return null;
  return <MenuCount count={found.data.items.length} more={found.data.next_cursor !== null} label="not taken" />;
}

function ActiveIncidents() {
  const path = usePath();
  const allowed = useSession().can('incidents:read');
  const asked = inWorkspace(ACTIVE, useWorkspaces().chosen);
  const found = useSharedData(allowed ? asked : null, (signal) => api.get<Page<Incident>>(asked, { signal }), {
    pollMs: 15_000,
  });
  const items = found.data?.items ?? [];
  if (items.length === 0) return null;
  return (
    <MenuSection title="Active incidents">
      <ul>
        {items.slice(0, 5).map((incident) => (
          <li key={incident.key}>
            <Link
              href={`/incidents/${incident.key}`}
              className="pl-side__entry"
              aria-current={path === `/incidents/${incident.key}` ? 'page' : undefined}
            >
              <span className="pl-key">{incident.key}</span>
              <span>{incident.title}</span>
              <WorkspaceName workspace={incident.workspace} />
            </Link>
          </li>
        ))}
      </ul>
      {(items.length > 5 || found.data!.next_cursor !== null) && (
        <Link href="/incidents" className="pl-side__rest">
          All open incidents
        </Link>
      )}
    </MenuSection>
  );
}

function OnCallNow() {
  const path = usePath();
  const { name } = useNames();
  const schedules = useSchedules();
  const { chosen } = useWorkspaces();
  const here = (schedules.data ?? []).filter((schedule) => chosen === null || schedule.workspace === chosen);
  const { shown, more } = useFolded(here, (schedule) => path === `/schedules/${schedule.id}`, 5);
  if (shown.length === 0) return null;
  return (
    <MenuSection title="On call now">
      <ul>
        {shown.map((schedule) => (
          <li key={schedule.id}>
            <Link
              href={`/schedules/${schedule.id}`}
              className="pl-side__entry"
              aria-current={path === `/schedules/${schedule.id}` ? 'page' : undefined}
            >
              <span>{schedule.now ? name(schedule.now.person) : 'Nobody'}</span>
              <small>
                {schedule.name}
                {schedule.now?.until && `, until ${when(schedule.now.until)}`}
              </small>
              <WorkspaceName workspace={schedule.workspace} />
            </Link>
          </li>
        ))}
      </ul>
      {more}
    </MenuSection>
  );
}

export function OnCallMenu() {
  return (
    <>
      <ActiveIncidents />
      <OnCallNow />
    </>
  );
}
