import { useState, type FormEvent } from 'react';
import { api } from './api';
import { Button } from './components/Button';
import { Dialog } from './components/Dialog';
import { Select } from './components/fields';
import { ShownOnce } from './components/ShownOnce';
import { ErrorState } from './components/states';
import { Time } from './components/Time';
import { signInLink, type Person } from './people';
import { HUB } from './hub';
import type { Choice } from './permissions';
import { useSession } from './session';
import { formatDateTime } from './time';

/** The body of `PUT /v1/people/{key}/sign-in-link`. */
interface NewLink {
  secret: string;
  expires_at: string;
}

/** Invites someone, makes a link for a new password, or takes the sign-in away. */
export function SignInDialog({
  person,
  choices,
  onClose,
  onChanged,
}: {
  person: Person;
  choices: Choice[];
  onClose: () => void;
  /** Runs after every try, because someone else may have changed it too. */
  onChanged: () => void;
}) {
  const { permissions: own, sign_in: signIn } = useSession();
  const [choice, setChoice] = useState(0);
  const [link, setLink] = useState<NewLink>();
  const [removing, setRemoving] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  const path = `/v1/people/${encodeURIComponent(person.key)}`;
  const isActive = person.sign_in === 'active';
  // Whoever signs in with Hub has their password there.
  const canMakeLink = !person.linked;

  async function run(action: () => Promise<void>) {
    setBusy(true);
    setError(undefined);
    try {
      await action();
    } catch (caught) {
      setError(caught);
    }
    setBusy(false);
    onChanged();
  }

  function makeLink(event: FormEvent) {
    event.preventDefault();
    const permissions = choices[choice]!.permissions(own);
    void run(async () => setLink(await api.put<NewLink>(`${path}/sign-in-link`, isActive ? {} : { permissions })));
  }

  const end = (what: string) =>
    run(async () => {
      await api.delete(`${path}/${what}`);
      onClose();
    });

  if (link) {
    return (
      <Dialog open title={`Link for ${person.name}`} onClose={onClose}>
        <ShownOnce
          label="Link"
          value={signInLink(link.secret)}
          hint={`Works once, until ${formatDateTime(link.expires_at)}. You cannot see it again after this.`}
          onDone={onClose}
        >
          Send this link to {person.name} privately. Whoever opens it can{' '}
          {signIn.with ? 'link this account to their own in Polder Hub' : 'choose the password'} and sign in as {person.name}.
        </ShownOnce>
      </Dialog>
    );
  }

  if (removing) {
    return (
      <Dialog open title={`Remove the sign-in of ${person.name}`} onClose={onClose}>
        <div className="pl-stack">
          {error !== undefined && <ErrorState error={error} />}
          <p>
            {person.name} is signed out everywhere and cannot sign in anymore. Open links for them, and links that they
            made for others, stop working.
          </p>
          <p>
            Their API tokens stop working too, also those of agents that act for them. Tokens of a service keep working,
            also when {person.name} made them. Check those on the API tokens page.
          </p>
          <p>The person stays in the list.</p>
          <div className="pl-actions">
            <Button variant="secondary" autoFocus onClick={() => setRemoving(false)}>
              Back
            </Button>
            <Button variant="danger" busy={busy} onClick={() => void end('sign-in')}>
              Remove sign-in
            </Button>
          </div>
        </div>
      </Dialog>
    );
  }

  const until = person.link_expires_at && <Time value={person.link_expires_at} />;
  return (
    <Dialog open title={person.sign_in === 'none' ? `Invite ${person.name}` : `Sign-in of ${person.name}`} onClose={onClose}>
      <form className="pl-stack" onSubmit={makeLink}>
        {error !== undefined && <ErrorState error={error} />}
        {isActive && !signIn.with && (
          <p>{person.name} can sign in. Forgot the password? Make a link to choose a new one.</p>
        )}
        {isActive && signIn.with && (
          <p>
            {person.linked
              ? `${person.name} signs in with ${HUB}. A forgotten password is replaced there.`
              : `${person.name} did not link an account in ${HUB} yet. Forgot the password here? Make a link to do it without.`}
          </p>
        )}
        {until && (
          <p>
            There is an open link until {until}. A new link replaces it.
          </p>
        )}
        {canMakeLink && <p>Nothing is sent. You get the link here, to pass on yourself.</p>}
        {!isActive && (
          <Select
            label={`What can ${person.name} do?`}
            hint="Accounts: inviting people, giving them a new password and removing their sign-in."
            value={choice}
            onChange={(event) => setChoice(Number(event.target.value))}
            options={choices.map(({ label }, index) => ({ value: String(index), label }))}
          />
        )}
        <div className="pl-actions">
          {isActive && (
            <Button variant="secondary" disabled={busy} onClick={() => setRemoving(true)}>
              Remove sign-in
            </Button>
          )}
          {until && (
            <Button variant="secondary" disabled={busy} onClick={() => void end('sign-in-link')}>
              Withdraw link
            </Button>
          )}
          {canMakeLink && (
            <Button type="submit" busy={busy}>
              {!isActive ? 'Make invitation link' : signIn.with ? 'Make link' : 'Make password link'}
            </Button>
          )}
        </div>
      </form>
    </Dialog>
  );
}
