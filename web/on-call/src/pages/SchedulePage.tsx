import { useState } from 'react';
import {
  api,
  Avatar,
  Button,
  Dialog,
  ErrorState,
  formatDate,
  formatDay,
  formatTime,
  Link,
  Loaded,
  OnCallSchedule,
  PageHeader,
  StatusTag,
  useData,
  useSession,
  type Page,
  type Shift,
  useOpenedWorkspace,
  ReadOnly,
  useWorkspaces,
  MoveWorkspace,
} from '@polder/ui';
import { NotMembers, Announce, useNames, useNow, when } from '../common';
import { OverrideForm } from '../components/OverrideForm';
import { RotationForm } from '../components/RotationForm';
import type { Planned, Rotation, Schedule } from '../model';
import { weekFrom, weekShifts, type Week } from '../week';
import { addDays, mondayOf, offsetName, toLocal } from '../zone';

const COLORS: Shift['color'][] = ['violet', undefined, 'orange'];

export function SchedulePage({ id }: { id: string }) {
  const path = `/v1/schedules/${encodeURIComponent(id)}`;
  const schedule = useData(path, async (signal) => {
    const { data, etag } = await api.getWithETag<Rotation>(path, { signal });
    return { rotation: data, etag };
  });
  if (schedule.data === undefined) {
    return (
      <>
        <PageHeader title="Schedule" />
        <Loaded data={schedule}>{() => null}</Loaded>
      </>
    );
  }
  return (
    <Loaded data={schedule}>
      {({ rotation, etag }) => (
        <Detail id={id} path={path} rotation={rotation} etag={etag} reload={schedule.refetch} />
      )}
    </Loaded>
  );
}

function Detail({
  id,
  path,
  rotation,
  etag,
  reload,
}: {
  id: string;
  path: string;
  rotation: Rotation;
  etag: string | null;
  reload: () => Promise<void>;
}) {
  const { canChange } = useWorkspaces();
  const canWrite = useSession().can('schedules:write') && canChange(rotation.workspace);
  useOpenedWorkspace(id, rotation.workspace);
  const { name } = useNames();
  const zone = rotation.time_zone;
  const today = toLocal(useNow(), zone).slice(0, 10);
  const [weeksAway, setWeeksAway] = useState(0);
  const week = weekFrom(addDays(mondayOf(today), weeksAway * 7), zone);
  // What the form started from, so that a save cannot silently use a newer version.
  const [editing, setEditing] = useState<{ rotation: Rotation; etag: string | null }>();
  const [adding, setAdding] = useState(false);
  const [removing, setRemoving] = useState<Planned>();
  const [busy, setBusy] = useState(false);
  const [removeError, setRemoveError] = useState<unknown>();
  const [news, setNews] = useState('');

  const from = week.bounds[0]!.toISOString();
  const until = week.bounds[7]!.toISOString();
  const shifts = useData(
    `${path}/shifts ${from}`,
    async (signal) => {
      const query = new URLSearchParams({ from, until });
      return (await api.get<Page<Planned>>(`${path}/shifts?${query}`, { signal })).items;
    },
    { pollMs: 30_000 },
  );
  const current = useData(
    `${path} now`,
    async (signal) => (await api.all<Schedule>('/v1/schedules', { signal })).find((each) => each.id === id),
    { pollMs: 30_000 },
  );

  async function saved(message: string) {
    setEditing(undefined);
    setAdding(false);
    setNews(message);
    await Promise.all([reload(), shifts.refetch(), current.refetch()]);
  }

  async function remove(shift: Planned) {
    setBusy(true);
    setRemoveError(undefined);
    try {
      await api.delete(`${path}/overrides/${encodeURIComponent(shift.override_id!)}`);
      setRemoving(undefined);
      await saved('The override is removed.');
    } catch (caught) {
      setRemoveError(caught);
    }
    setBusy(false);
  }

  const days = rotation.shift_days === 1 ? '1 day' : `${rotation.shift_days} days`;
  const range = `${formatDate(`${week.dates[0]}T12:00:00Z`, { timeZone: 'UTC' })} to ${formatDate(`${week.dates[6]}T12:00:00Z`, { timeZone: 'UTC' })}`;
  const now = current.data?.now;

  return (
    <>
      <PageHeader
        title={rotation.name}
        actions={
          canWrite && (
            <div className="pl-row">
              <Button variant="secondary" onClick={() => setEditing({ rotation, etag })}>
                Edit rotation
              </Button>
              {rotation.workspace !== undefined && (
                <MoveWorkspace
                  what={rotation.name}
                  workspace={rotation.workspace}
                  along="Its overrides move along. A schedule that a policy pages cannot be moved."
                  onMove={async (workspace) => {
                    await api.put(path, { ...rotation, workspace }, { ifMatch: etag ?? undefined });
                    await reload();
                  }}
                />
              )}
              <Button icon="plus" onClick={() => setAdding(true)}>
                Add override
              </Button>
            </div>
          )
        }
      >
        Handoff at {rotation.handoff_time.slice(0, 5)}, {zone} time. Shifts of {days}.
      </PageHeader>
      <Announce>{news}</Announce>
      <ReadOnly workspace={rotation.workspace} />
      <NotMembers keys={rotation.not_members} />
      {current.data && (
        <section className="oc-hero" aria-label="On call now">
          <Avatar name={now ? name(now.person) : '?'} size={56} decorative />
          <div>
            <h2>{now ? `${name(now.person)} is on call` : 'Nobody is on call'}</h2>
            <p>
              {now?.until
                ? `Until ${when(now.until)}, your time.`
                : now
                  ? 'With no end.'
                  : 'The first shift has not started.'}
            </p>
          </div>
        </section>
      )}
      <section className="pl-stack" aria-labelledby="week">
        <div className="oc-week">
          <h2 id="week" aria-live="polite">
            {range}
          </h2>
          <Button variant="secondary" onClick={() => setWeeksAway(weeksAway - 1)}>
            Previous<span className="pl-hidden"> week</span>
          </Button>
          <Button variant="secondary" onClick={() => setWeeksAway(0)} disabled={weeksAway === 0}>
            Today
          </Button>
          <Button variant="secondary" onClick={() => setWeeksAway(weeksAway + 1)}>
            Next<span className="pl-hidden"> week</span>
          </Button>
        </div>
        <Loaded data={shifts}>
          {(planned) => (
            <WeekPlan
              planned={planned}
              week={week}
              rotation={rotation}
              today={today}
              name={name}
              onRemove={canWrite ? setRemoving : undefined}
            />
          )}
        </Loaded>
      </section>
      <section className="oc-panel" aria-labelledby="rotates">
        <h2 id="rotates">How it rotates</h2>
        <dl className="oc-facts">
          <div>
            <dt>Order</dt>
            <dd>{rotation.people.map(name).join(', ')}</dd>
          </div>
          <div>
            <dt>Shifts</dt>
            <dd>{days}</dd>
          </div>
          <div>
            <dt>Handoff</dt>
            <dd>{rotation.handoff_time.slice(0, 5)}</dd>
          </div>
          <div>
            <dt>Started on</dt>
            <dd>{formatDate(`${rotation.starts_on}T12:00:00Z`, { timeZone: 'UTC' })}</dd>
          </div>
        </dl>
        <Link href="/schedules">All schedules</Link>
      </section>

      <Dialog open={editing !== undefined} title="Edit rotation" onClose={() => setEditing(undefined)}>
        {editing && (
          <RotationForm
            key={editing.etag}
            id={id}
            rotation={editing.rotation}
            etag={editing.etag}
            onCancel={() => setEditing(undefined)}
            onSaved={() => void saved('The schedule is saved.')}
            onReload={async () => {
              const latest = await api.getWithETag<Rotation>(path);
              setEditing({ rotation: latest.data, etag: latest.etag });
              await reload();
            }}
          />
        )}
      </Dialog>
      <Dialog open={adding} title="Add override" onClose={() => setAdding(false)}>
        <OverrideForm
          scheduleId={id}
          workspace={rotation.workspace}
          timeZone={zone}
          onCancel={() => setAdding(false)}
          onSaved={() => void saved('The override is saved.')}
        />
      </Dialog>
      <Dialog open={removing !== undefined} title="Remove override?" onClose={() => setRemoving(undefined)}>
        {removing && (
          <div className="pl-stack">
            {removeError !== undefined && <ErrorState error={removeError} />}
            <p>
              The whole override of {name(removing.person)} is removed, also the part outside this week. The
              rotation applies again.
            </p>
            <div className="pl-actions">
              <Button variant="secondary" onClick={() => setRemoving(undefined)}>
                Cancel
              </Button>
              <Button variant="danger" busy={busy} onClick={() => void remove(removing)}>
                Remove override
              </Button>
            </div>
          </div>
        )}
      </Dialog>
    </>
  );
}

function WeekPlan({
  planned,
  week,
  rotation,
  today,
  name,
  onRemove,
}: {
  planned: Planned[];
  week: Week;
  rotation: Rotation;
  today: string;
  name: (key: string) => string;
  onRemove?: (shift: Planned) => void;
}) {
  const zone = rotation.time_zone;
  const now = Date.now();
  const isNow = (shift: Planned) => Date.parse(shift.from) <= now && now < Date.parse(shift.until);
  const columns = week.dates.map((date) => {
    const day = formatDay(`${date}T12:00:00Z`, { timeZone: 'UTC' });
    return date === today ? `${day}, today` : day;
  });
  const bar = weekShifts(planned, week, (shift) => ({
    person: name(shift.person),
    now: isNow(shift),
    override: shift.override_id !== null,
    color: COLORS[Math.max(0, rotation.people.indexOf(shift.person)) % COLORS.length],
  }));
  // With a clock change, the offset tells two equal times apart.
  const changes = offsetName(week.bounds[0]!, zone) !== offsetName(week.bounds[7]!, zone);
  const moment = (value: string) => {
    const date = `${formatDay(value, { timeZone: zone })} ${formatTime(value, { timeZone: zone })}`;
    return changes ? `${date} (${offsetName(value, zone)})` : date;
  };

  return (
    <>
      <OnCallSchedule label="Week" days={columns} rows={[{ name: 'On call', shifts: bar }]} />
      {changes && <p className="pl-muted">The clock changes this week, so one day is shorter or longer.</p>}
      {planned.length === 0 ? (
        <p>Nobody is on call in this week.</p>
      ) : (
        <ul className="oc-shifts" aria-label={`Shifts this week, in ${zone} time`}>
          {planned.map((shift) => (
            <li key={shift.from} className={shift.override_id ? 'oc-shift oc-shift--override' : 'oc-shift'}>
              <span className="oc-shift__who">
                <strong>{name(shift.person)}</strong>
                {shift.override_id && <StatusTag tone="warning">Override</StatusTag>}
                {isNow(shift) && <StatusTag tone="progress">Now</StatusTag>}
              </span>
              <span>
                {Date.parse(shift.from) <= week.bounds[0]!.getTime() ? 'Before this week' : moment(shift.from)} to{' '}
                {Date.parse(shift.until) >= week.bounds[7]!.getTime() ? 'after this week' : moment(shift.until)}
              </span>
              {shift.override_id && onRemove && (
                <Button variant="quiet" onClick={() => onRemove(shift)}>
                  Remove override<span className="pl-hidden"> of {name(shift.person)}</span>
                </Button>
              )}
            </li>
          ))}
        </ul>
      )}
    </>
  );
}
