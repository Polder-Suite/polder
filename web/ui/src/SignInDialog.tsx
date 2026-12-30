import { useRef, useState, type FormEvent } from 'react';
import { api } from './api';
import { Button } from './components/Button';
import { Dialog } from './components/Dialog';
import { Select, TextField } from './components/fields';
import { ErrorState } from './components/states';
import { Time } from './components/Time';
import { signInLink, type Person } from './people';
import { useSession } from './session';
import { formatDateTime } from './time';

/** The body of `PUT /v1/people/{key}/sign-in-link`. */
interface NewLink {
  secret: string;
  expires_at: string;
}

/** Few choices on purpose. The API accepts any set of permissions. */
const CHOICES = {
  most: 'Everything except accounts',
  read: 'Only look',
  all: 'Everything, also accounts',
};
type Choice = keyof typeof CHOICES;

/** Invites someone, makes a link for a new password, or takes the sign-in away. */
export function SignInDialog({
  person,
  onClose,
  onChanged,
}: {
  person: Person;
  onClose: () => void;
  /** Runs after every try, because someone else may have changed it too. */
  onChanged: () => void;
}) {
  const { permissions: own } = useSession();
  const [choice, setChoice] = useState<Choice>('most');
  const [link, setLink] = useState<NewLink>();
  const [removing, setRemoving] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  const path = `/v1/people/${encodeURIComponent(person.key)}`;
  const isActive = person.sign_in === 'active';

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
    const permissions = {
      all: ['all'],
      most: own.filter((name) => name !== 'accounts:write'),
      read: own.filter((name) => name.endsWith(':read')),
    }[choice];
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
        <NewLinkView person={person} link={link} onDone={onClose} />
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
          <p>The person stays in the list. Their API tokens keep working.</p>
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
        {isActive && <p>{person.name} can sign in. Forgot the password? Make a link to choose a new one.</p>}
        {until && (
          <p>
            There is an open link until {until}. A new link replaces it.
          </p>
        )}
        <p>Nothing is sent. You get the link here, to pass on yourself.</p>
        {!isActive && (
          <Select
            label={`What can ${person.name} do?`}
            hint="Accounts: inviting people, giving them a new password and removing their sign-in."
            value={choice}
            onChange={(event) => setChoice(event.target.value as Choice)}
            options={Object.entries(CHOICES).map(([value, label]) => ({ value, label }))}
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
          <Button type="submit" busy={busy}>
            {isActive ? 'Make password link' : 'Make invitation link'}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

function NewLinkView({ person, link, onDone }: { person: Person; link: NewLink; onDone: () => void }) {
  const [copied, setCopied] = useState<boolean>();
  const input = useRef<HTMLInputElement>(null);

  async function copy() {
    input.current?.select();
    try {
      await navigator.clipboard.writeText(input.current!.value);
      setCopied(true);
    } catch {
      // The clipboard only works over https. This older way also works without it.
      setCopied(document.execCommand?.('copy') ?? false);
    }
  }

  return (
    <div className="pl-stack">
      <p>
        Send this link to {person.name} privately. Whoever opens it can choose the password and sign in as {person.name}.
      </p>
      <TextField
        ref={input}
        label="Link"
        hint={`Works once, until ${formatDateTime(link.expires_at)}. You cannot see it again after this.`}
        value={signInLink(link.secret)}
        onFocus={(event) => event.target.select()}
        autoFocus
        readOnly
      />
      <p className="pl-muted" role="status">
        {copied === true && 'Copied.'}
        {copied === false && 'Copying did not work. Select the link and copy it yourself.'}
      </p>
      <div className="pl-actions">
        <Button variant="secondary" onClick={onDone}>
          Done
        </Button>
        <Button icon="link" onClick={() => void copy()}>
          Copy link
        </Button>
      </div>
    </div>
  );
}
