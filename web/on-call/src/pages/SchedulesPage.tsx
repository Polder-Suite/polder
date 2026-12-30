import {
  api,
  Avatar,
  Button,
  Dialog,
  EmptyState,
  Link,
  Loaded,
  navigate,
  PageHeader,
  useData,
  useSearch,
  useSession,
} from '@polder/ui';
import { useNames, when } from '../common';
import { RotationForm } from '../components/RotationForm';
import type { Schedule } from '../model';

export function SchedulesPage() {
  const schedules = useData('/v1/schedules', (signal) => api.all<Schedule>('/v1/schedules', { signal }), {
    pollMs: 60_000,
  });
  const { name } = useNames();
  const canWrite = useSession().can('schedules:write');
  const creating = useSearch().has('new') && canWrite;
  const add = canWrite && (
    <Button icon="plus" onClick={() => navigate('/schedules?new')}>
      New schedule
    </Button>
  );
  const close = () => navigate('/schedules', { replace: true });

  return (
    <>
      <PageHeader title="Schedules" actions={add}>
        Who takes turns, and who is on call now.
      </PageHeader>
      <Loaded data={schedules}>
        {(items) =>
          items.length === 0 ? (
            <EmptyState title="There are no schedules yet" action={add}>
              A schedule says whose turn it is.
            </EmptyState>
          ) : (
            <ul className="oc-cards" aria-label="Schedules">
              {items.map((schedule) => (
                <li key={schedule.id} className="oc-card">
                  <h2>
                    <Link href={`/schedules/${schedule.id}`}>{schedule.name}</Link>
                  </h2>
                  <div className="oc-who">
                    <Avatar name={schedule.now ? name(schedule.now.person) : '?'} size={36} decorative />
                    <span>
                      <strong>{schedule.now ? `${name(schedule.now.person)} is on call` : 'Nobody is on call'}</strong>
                      <br />
                      <span className="pl-muted">
                        {schedule.now?.until
                          ? `Until ${when(schedule.now.until)}`
                          : schedule.now
                            ? 'With no end'
                            : 'The first shift has not started'}
                      </span>
                    </span>
                  </div>
                  <p className="pl-muted">
                    {schedule.shift_days === 1 ? 'Shifts of 1 day' : `Shifts of ${schedule.shift_days} days`},{' '}
                    {schedule.time_zone}
                  </p>
                </li>
              ))}
            </ul>
          )
        }
      </Loaded>
      <Dialog open={creating} title="New schedule" onClose={close}>
        <RotationForm
          taken={(schedules.data ?? []).map((schedule) => schedule.id)}
          onCancel={close}
          onSaved={(id) => navigate(`/schedules/${id}`)}
        />
      </Dialog>
    </>
  );
}
