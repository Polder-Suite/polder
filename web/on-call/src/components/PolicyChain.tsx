import { Avatar, Link, StatusTag } from '@polder/ui';
import { useNames } from '../common';
import { METHODS, type Schedule, type Step } from '../model';

export function waitText(minutes: number) {
  return minutes === 0 ? 'Right away' : `After ${minutes} min`;
}

/** The steps of a policy, in the order in which they run. */
export function PolicyChain({ steps, schedules }: { steps: Step[]; schedules: Schedule[] }) {
  const { name } = useNames();
  return (
    <ol className="oc-chain">
      {steps.map((step, index) => {
        const schedule = schedules.find((each) => each.id === step.schedule);
        const title = step.person !== undefined ? name(step.person) : (schedule?.name ?? step.schedule);
        const onCall = schedule?.now ? name(schedule.now.person) : null;
        return (
          <li key={index}>
            <span className="oc-chain__when">{waitText(step.after_minutes)}</span>
            <div className="oc-chain__card">
              <div className="oc-who">
                <Avatar name={title} kind={step.schedule !== undefined ? 'thing' : 'person'} size={36} decorative />
                <span>
                  <strong>
                    {step.schedule !== undefined ? <Link href={`/schedules/${step.schedule}`}>{title}</Link> : title}
                  </strong>
                  <br />
                  <span className="pl-muted">
                    {step.schedule === undefined
                      ? 'Person'
                      : onCall
                        ? `Schedule, now ${onCall}`
                        : 'Schedule, nobody on call now'}
                  </span>
                </span>
              </div>
              <div className="pl-row">
                {METHODS.filter((method) => step.notify.includes(method.value)).map((method) => (
                  <StatusTag key={method.value}>{method.label}</StatusTag>
                ))}
              </div>
            </div>
          </li>
        );
      })}
    </ol>
  );
}
