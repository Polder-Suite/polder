import { useState, type FormEvent } from 'react';
import { api, Button, ComboField, ErrorState, LoadingState, useData, useSession, WorkspaceName } from '@polder/ui';
import { useNames, when } from '../common';
import type { OnCallAnswer } from '../model';
import { waitText } from './PolicyChain';

export function WhoWouldBePaged({ services, initial = '' }: { services: string[]; initial?: string }) {
  const { name } = useNames();
  const [typed, setTyped] = useState(initial);
  const [asked, setAsked] = useState(initial);
  const answer = useData(asked ? `on-call ${asked}` : null, (signal) =>
    api.get<OnCallAnswer>(`/v1/on-call?${new URLSearchParams({ service: asked })}`, { signal }),
  );
  if (!useSession().can('schedules:read')) return null;

  function ask(event: FormEvent) {
    event.preventDefault();
    const service = typed.trim();
    if (service === asked) void answer.refetch();
    else setAsked(service);
  }

  return (
    <section className="oc-panel" aria-labelledby="who-paged">
      <h2 id="who-paged">Who would be paged now?</h2>
      <form className="oc-filter" onSubmit={ask}>
        <ComboField
          label="Service key"
          value={typed}
          onChange={setTyped}
          suggestions={services}
          autoCapitalize="none"
          required
        />
        <Button type="submit" variant="secondary">
          Show
        </Button>
      </form>
      <div aria-live="polite" className="pl-stack">
        {answer.loading && <LoadingState />}
        {answer.error !== undefined && <ErrorState error={answer.error} />}
        {answer.data && (
          <>
            <p>
              For <span className="pl-key">{answer.data.service}</span>, with the policy{' '}
              <span className="pl-key">{answer.data.policy}</span> <WorkspaceName workspace={answer.data.workspace} always />:
            </p>
            <ol className="oc-list">
              {answer.data.steps.map((step, index) => (
                <li key={index}>
                  <span className="pl-muted">{waitText(step.after_minutes)}: </span>
                  <strong>{step.person ? name(step.person) : 'Nobody is on call'}</strong>
                  {step.until && <span className="pl-muted">, until {when(step.until)}</span>}
                </li>
              ))}
            </ol>
          </>
        )}
      </div>
    </section>
  );
}
