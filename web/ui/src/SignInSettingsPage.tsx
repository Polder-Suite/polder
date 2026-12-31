import { useState } from 'react';
import { api } from './api';
import { Button } from './components/Button';
import { Dialog } from './components/Dialog';
import { Banner } from './components/display';
import { Checkbox, Select } from './components/fields';
import { ErrorState, Loaded, PageHeader } from './components/states';
import { Time } from './components/Time';
import { browser, HUB, type HubLink, type Redirect } from './hub';
import { MOST, READ } from './permissions';
import { useSession } from './session';
import { useSubmit } from './shell/Gate';
import { useData } from './useData';

/** The body of `GET /v1/hub`. */
interface Settings {
  hub: HubLink;
  connection: Connection | null;
  not_linked: string[];
  old_passwords: string[];
  /** Only the workspace that set up Hub connects this product. Missing means no. */
  can_connect?: boolean;
}

interface Connection {
  connected_at: string;
  /** What everybody in Hub may do here. Null when they need to be given access. */
  everyone_permissions: string[] | null;
}

/** How people sign in to this product. */
export function SignInSettingsPage() {
  const settings = useData('/v1/hub', (signal) => api.get<Settings>('/v1/hub', { signal }));
  return (
    <>
      <PageHeader title="Sign-in">How people sign in to this product.</PageHeader>
      <Loaded data={settings}>
        {({ hub, connection, not_linked: notLinked, old_passwords: oldPasswords, can_connect: canConnect }) =>
          connection ? (
            <Connected
              hub={hub}
              connection={connection}
              notLinked={notLinked}
              oldPasswords={oldPasswords}
              onChanged={() => void settings.refetch()}
            />
          ) : (
            <NotConnected hub={hub} canConnect={canConnect === true} />
          )
        }
      </Loaded>
    </>
  );
}

function NotConnected({ hub, canConnect }: { hub: HubLink; canConnect: boolean }) {
  const { busy, error, onSubmit } = useSubmit(async () => {
    browser.go((await api.post<Redirect>('/v1/hub/connect', {})).redirect);
  });
  if (!canConnect) {
    return (
      <section className="pl-panel pl-stack pl-narrow">
        <Banner tone="warning" title={`Not connected to ${HUB} yet.`}>
          Until it is connected, nobody can sign in. An administrator of the workspace that set up {HUB} can connect it.
        </Banner>
      </section>
    );
  }
  return (
    <section className="pl-panel pl-stack pl-narrow">
      <Banner tone="warning" title={`Not connected to ${HUB} yet.`}>
        Until you connect, nobody can sign in. People who are signed in stay signed in.
      </Banner>
      <p>
        Everybody signs in with {HUB} at <a href={hub.address}>{hub.address}</a>. Approve this product there as an
        administrator of {HUB}.
      </p>
      {error !== undefined && <ErrorState error={error} />}
      <form className="pl-stack" onSubmit={onSubmit}>
        <div className="pl-actions">
          <Button type="submit" busy={busy}>
            Connect to {HUB}
          </Button>
        </div>
      </form>
    </section>
  );
}

function Connected({
  hub,
  connection,
  notLinked,
  oldPasswords,
  onChanged,
}: {
  hub: HubLink;
  connection: Connection;
  notLinked: string[];
  oldPasswords: string[];
  onChanged: () => void;
}) {
  const [removing, setRemoving] = useState(false);
  return (
    <>
      <section className="pl-panel pl-stack pl-narrow">
        <h2>{HUB}</h2>
        <p>
          Connected to <a href={hub.address}>{hub.address}</a> since <Time value={connection.connected_at} />.
        </p>
        <p>
          Everybody signs in through {HUB}. What someone may do stays a setting of this product, on the People page.
        </p>
      </section>
      {notLinked.length > 0 && (
        <section className="pl-panel pl-stack pl-narrow">
          <h2>Not in {HUB} yet</h2>
          <p>
            These people have an account here from before {HUB}. They can sign in at {HUB} and link their account once,
            or you can link them on the People page.
          </p>
          <ul>
            {notLinked.map((name, index) => (
              <li key={index}>{name}</li>
            ))}
          </ul>
        </section>
      )}
      <Everyone connection={connection} onChanged={onChanged} />
      {oldPasswords.length > 0 && (
        <section className="pl-panel pl-stack pl-narrow">
          <h2>Old passwords</h2>
          <p>
            These accounts still have a password from before {HUB}. It can only be used once, to link the account after
            signing in at {HUB}.
          </p>
          <ul>
            {oldPasswords.map((name, index) => (
              <li key={index}>{name}</li>
            ))}
          </ul>
          <div>
            <Button variant="danger" onClick={() => setRemoving(true)}>
              Remove old passwords
            </Button>
          </div>
        </section>
      )}
      <Dialog open={removing} title="Remove old passwords" onClose={() => setRemoving(false)}>
        <RemoveOldPasswords
          onClose={() => setRemoving(false)}
          onRemoved={() => {
            setRemoving(false);
            onChanged();
          }}
        />
      </Dialog>
    </>
  );
}

function Everyone({ connection, onChanged }: { connection: Connection; onChanged: () => void }) {
  const { permissions: own } = useSession();
  const current = connection.everyone_permissions;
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
          label={`Everybody in ${HUB} gets in`}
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

function RemoveOldPasswords({ onClose, onRemoved }: { onClose: () => void; onRemoved: () => void }) {
  const { busy, error, onSubmit } = useSubmit(async () => {
    await api.delete('/v1/hub/old-passwords');
    onRemoved();
  });
  return (
    <form className="pl-stack" onSubmit={onSubmit}>
      {error !== undefined && <ErrorState error={error} />}
      <p>
        Old passwords are deleted. People who did not link their account yet can only get in after an administrator gives
        them access on the People page.
      </p>
      <div className="pl-actions">
        <Button variant="secondary" autoFocus onClick={onClose}>
          Cancel
        </Button>
        <Button type="submit" variant="danger" busy={busy}>
          Remove old passwords
        </Button>
      </div>
    </form>
  );
}
