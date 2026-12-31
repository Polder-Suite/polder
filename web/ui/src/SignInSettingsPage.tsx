import { useState } from 'react';
import { api } from './api';
import { Button } from './components/Button';
import { Checkbox } from './components/fields';
import { Select } from './components/Select';
import { ErrorState, Loaded, PageHeader } from './components/states';
import { MOST, READ } from './permissions';
import { useSession } from './session';
import { useSubmit } from './shell/Gate';
import { useData } from './useData';

/** The body of `GET /v1/hub`. */
interface Settings {
  /** What everybody in the organisation may do here. Null when they need to be given access. */
  everyone_permissions: string[] | null;
}

/** Who gets in to this product. */
export function SignInSettingsPage() {
  const settings = useData('/v1/hub', (signal) => api.get<Settings>('/v1/hub', { signal }));
  return (
    <>
      <PageHeader title="Sign-in">How people sign in to this product.</PageHeader>
      <Loaded data={settings}>
        {({ everyone_permissions: current }) => (
          <Everyone current={current} onChanged={() => void settings.refetch()} />
        )}
      </Loaded>
    </>
  );
}

function Everyone({ current, onChanged }: { current: string[] | null; onChanged: () => void }) {
  const { permissions: own } = useSession();
  const reads = READ.permissions(own);
  const [on, setOn] = useState(current !== null);
  const [choice, setChoice] = useState(current && current.length > reads.length ? 'most' : 'read');
  const [saved, setSaved] = useState(false);
  const { busy, error, onSubmit } = useSubmit(async () => {
    const permissions = on ? (choice === 'most' ? MOST : READ).permissions(own) : null;
    await api.put('/v1/hub/everyone', { permissions });
    setSaved(true);
    onChanged();
  });
  return (
    <section className="pl-panel pl-stack pl-narrow">
      <h2>Who gets in</h2>
      {error !== undefined && <ErrorState error={error} />}
      <form className="pl-stack" onSubmit={onSubmit} onChange={() => setSaved(false)}>
        <Checkbox
          label="Everybody in your organisation gets in"
          hint="Someone new gets an account here at their first sign-in. Without this, give people access on the People page."
          checked={on}
          onChange={(event) => setOn(event.target.checked)}
        />
        {on && (
          <Select
            label="What can they do?"
            hint="For people who are new here. It does not change anybody who has an account."
            value={choice}
            onChange={(event) => setChoice(event.target.value)}
            options={[
              { value: 'read', label: READ.label },
              { value: 'most', label: MOST.label },
            ]}
          />
        )}
        <div className="pl-actions">
          <span className="pl-muted" role="status">
            {saved && 'Saved.'}
          </span>
          <Button type="submit" variant="secondary" busy={busy && !saved}>
            Save
          </Button>
        </div>
      </form>
    </section>
  );
}
