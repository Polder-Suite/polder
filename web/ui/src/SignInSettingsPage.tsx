import { useState } from 'react';
import { api } from './api';
import { Button } from './components/Button';
import { Dialog } from './components/Dialog';
import { Banner } from './components/display';
import { Checkbox, Select } from './components/fields';
import { ErrorState, Loaded, PageHeader } from './components/states';
import { Time } from './components/Time';
import { browser, HUB, isNotEncrypted, type Redirect } from './hub';
import { MOST, READ } from './permissions';
import { useSession } from './session';
import { useSubmit } from './shell/Gate';
import { HubAddress } from './shell/HubAddress';
import { useData } from './useData';

/** The body of `GET /v1/hub`. */
interface Settings {
  connection: Connection | null;
  not_linked: string[];
  without_password: string[];
}

interface Connection {
  address: string;
  /** What everybody in Hub may do here. Null when they need an invitation. */
  everyone_permissions: string[] | null;
  connected_at: string;
  /** Empty until someone signed in with it. */
  confirmed_at: string | null;
}

/** How people sign in to this product. */
export function SignInSettingsPage() {
  const settings = useData('/v1/hub', (signal) => api.get<Settings>('/v1/hub', { signal }));
  return (
    <>
      <PageHeader title="Sign-in">How people sign in to this product.</PageHeader>
      <Loaded data={settings}>
        {({ connection, ...people }) =>
          connection ? (
            <Connected connection={connection} {...people} onChanged={() => void settings.refetch()} />
          ) : (
            <NotConnected />
          )
        }
      </Loaded>
    </>
  );
}

function NotConnected() {
  const [address, setAddress] = useState('');
  const [accepted, setAccepted] = useState(false);
  const { busy, error, onSubmit } = useSubmit(async () => {
    const body = { address: address.trim(), accept_http: accepted };
    browser.go((await api.put<Redirect>('/v1/hub/connect', body)).redirect);
  });
  return (
    <section className="pl-panel pl-stack pl-narrow">
      <p>People sign in with a password that belongs to this product.</p>
      <h2>Connect {HUB}</h2>
      <p>
        {HUB} is a separate program that keeps one account per person for all your Polder products. Everybody signs in
        there once. What someone may do stays a setting of each product.
      </p>
      <p>
        You go to {HUB} to approve this. You need to be an administrator there. Your account here is then linked to your
        account there.
      </p>
      {error !== undefined && !isNotEncrypted(error) && <ErrorState error={error} />}
      <form className="pl-stack" onSubmit={onSubmit}>
        <HubAddress
          value={address}
          onChange={setAddress}
          notEncrypted={isNotEncrypted(error) || accepted}
          accepted={accepted}
          onAccept={setAccepted}
        />
        <div className="pl-actions">
          <Button type="submit" busy={busy}>
            Continue in {HUB}
          </Button>
        </div>
      </form>
    </section>
  );
}

function Connected({
  connection,
  not_linked: notLinked,
  without_password: withoutPassword,
  onChanged,
}: Omit<Settings, 'connection'> & { connection: Connection; onChanged: () => void }) {
  const [leaving, setLeaving] = useState(false);
  return (
    <>
      <section className="pl-panel pl-stack pl-narrow">
        <h2>{HUB}</h2>
        <p>
          Connected to <a href={connection.address}>{connection.address}</a> since <Time value={connection.connected_at} />.
        </p>
        {connection.confirmed_at ? (
          <p>
            Everybody signs in there. Only people with all permissions can also use their password here, for when {HUB}{' '}
            does not work.
          </p>
        ) : (
          <Banner tone="warning" title="Nobody signed in with it yet.">
            Until someone does, passwords keep working for everybody. Sign out and choose “Sign in with {HUB}” to try it.
          </Banner>
        )}
      </section>
      {notLinked.length > 0 && (
        <section className="pl-panel pl-stack pl-narrow">
          <h2>Not linked yet</h2>
          <p>
            These people sign in at {HUB} and then show once, with their password here, which account is theirs. They need
            an account in {HUB} for that.
          </p>
          <ul>
            {notLinked.map((name, index) => (
              <li key={index}>{name}</li>
            ))}
          </ul>
        </section>
      )}
      <Everyone connection={connection} onChanged={onChanged} />
      <section className="pl-panel pl-stack pl-narrow">
        <h2>Disconnect</h2>
        <p>Everybody then signs in with a password here again.</p>
        <div>
          <Button variant="danger" onClick={() => setLeaving(true)}>
            Disconnect {HUB}
          </Button>
        </div>
      </section>
      <Dialog open={leaving} title={`Disconnect ${HUB}`} onClose={() => setLeaving(false)}>
        <Disconnect withoutPassword={withoutPassword} onClose={() => setLeaving(false)} />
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
      <form
        className="pl-stack"
        onSubmit={onSubmit}
        onChange={() => setSaved(false)}
      >
        <Checkbox
          label={`Everybody in ${HUB} gets in`}
          hint="Someone new gets an account here at their first sign-in. Without this, people need an invitation."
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

function Disconnect({ withoutPassword, onClose }: { withoutPassword: string[]; onClose: () => void }) {
  const { busy, error, onSubmit } = useSubmit(async () => {
    await api.delete('/v1/hub');
    // The menu and the sign-in page change too.
    window.location.reload();
  });
  return (
    <form className="pl-stack" onSubmit={onSubmit}>
      {error !== undefined && <ErrorState error={error} />}
      <p>Passwords that people had here work again. Accounts and permissions stay. People who are signed in stay signed in.</p>
      {withoutPassword.length > 0 && (
        <>
          <p>These people have no password here. Make a link for each of them on the People page:</p>
          <ul>
            {withoutPassword.map((name, index) => (
              <li key={index}>{name}</li>
            ))}
          </ul>
        </>
      )}
      <div className="pl-actions">
        <Button variant="secondary" autoFocus onClick={onClose}>
          Cancel
        </Button>
        <Button type="submit" variant="danger" busy={busy}>
          Disconnect
        </Button>
      </div>
    </form>
  );
}
