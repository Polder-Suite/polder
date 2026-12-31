import {
  Avatar,
  Button,
  Dialog,
  EmptyState,
  Link,
  Loaded,
  navigate,
  PageHeader,
  useSearch,
  useSession,
  useWorkspaces,
  ReadOnly,
} from '@polder/ui';
import { useNames, useSchedules, when } from '../common';
import { RotationForm } from '../components/RotationForm';

export function SchedulesPage() {
  const schedules = useSchedules();
  const { name } = useNames();
  const { current, many, canMake } = useWorkspaces();
  const canWrite = useSession().can('schedules:write') && canMake;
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
      <ReadOnly />
      <Loaded data={schedules}>
        {(all) => {
          const items = all.filter((schedule) => current === null || schedule.workspace === current);
          return items.length === 0 ? (
            <EmptyState title={many ? 'This workspace has no schedules' : 'There are no schedules yet'} action={add}>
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
          );
        }}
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
