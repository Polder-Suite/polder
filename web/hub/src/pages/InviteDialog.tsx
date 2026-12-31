import { useState, type FormEvent } from 'react';
import {
  api,
  Button,
  Dialog,
  ErrorState,
  formatDateTime,
  Select,
  ShownOnce,
  Time,
  useSession,
  type Choice,
  type Person,
} from '@polder/ui';
import { SET_PASSWORD_PATH } from './SetPasswordScreen';

/** The body of `PUT /v1/people/{key}/sign-in-link`. */
interface NewLink {
  secret: string;
  expires_at: string;
}

function signInLink(secret: string): string {
  return `${window.location.origin}${SET_PASSWORD_PATH}#${secret}`;
}

/** Invites someone to Hub, makes a link for a new password, or blocks/unblocks them. */
export function InviteDialog({
  person,
  blocked,
  choices,
  onClose,
  onChanged,
}: {
  person: Person;
  blocked: boolean;
  choices: Choice[];
  onClose: () => void;
  /** Runs after every try, because someone else may have changed it too. */
  onChanged: () => void;
}) {
  const { permissions: own } = useSession();
  const [choice, setChoice] = useState(0);
  const [link, setLink] = useState<NewLink>();
  const [confirmingBlock, setConfirmingBlock] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  const path = `/v1/people/${encodeURIComponent(person.key)}/sign-in-link`;
  const blockPath = `/v1/people/${encodeURIComponent(person.key)}/block`;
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
    const permissions = choices[choice]!.permissions(own);
    void run(async () => setLink(await api.put<NewLink>(path, isActive ? {} : { permissions })));
  }

  const withdraw = () =>
    run(async () => {
      await api.delete(path);
      onClose();
    });

  const toggleBlock = (shouldBlock: boolean) =>
    run(async () => {
      if (shouldBlock) await api.put(blockPath, {});
      else await api.delete(blockPath);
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
          Send this link to {person.name} privately. Whoever opens it can choose the password and sign in as{' '}
          {person.name}.
        </ShownOnce>
      </Dialog>
    );
  }

  if (confirmingBlock) {
    return (
      <Dialog open title={`Block ${person.name}`} onClose={onClose}>
        <div className="pl-stack">
          {error !== undefined && <ErrorState error={error} />}
          <p>
            {person.name} is signed out of Polder Hub and cannot sign in to any connected product anymore. Their open
            sessions and personal or agent API tokens stop working in products on the next check.
          </p>
          <p>Service tokens keep working. You can unblock {person.name} later.</p>
          <div className="pl-actions">
            <Button variant="secondary" autoFocus onClick={() => setConfirmingBlock(false)}>
              Back
            </Button>
            <Button variant="danger" busy={busy} onClick={() => void toggleBlock(true)}>
              Block person
            </Button>
          </div>
        </div>
      </Dialog>
    );
  }

  const until = person.link_expires_at && <Time value={person.link_expires_at} />;
  return (
    <Dialog
      open
      title={person.sign_in === 'none' ? `Invite ${person.name}` : `Sign-in of ${person.name}`}
      onClose={onClose}
    >
      <form className="pl-stack" onSubmit={makeLink}>
        {error !== undefined && <ErrorState error={error} />}
        {blocked ? (
          <p>
            {person.name} is blocked and cannot sign in to Polder Hub or any connected product. Unblock them to allow
            sign-in again.
          </p>
        ) : (
          <>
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
                hint="Each product decides separately what someone may do there."
                value={choice}
                onChange={(event) => setChoice(Number(event.target.value))}
                options={choices.map(({ label }, index) => ({ value: String(index), label }))}
              />
            )}
          </>
        )}
        <div className="pl-actions">
          {blocked ? (
            <Button busy={busy} onClick={() => void toggleBlock(false)}>
              Unblock
            </Button>
          ) : (
            <>
              <Button variant="secondary" disabled={busy} onClick={() => setConfirmingBlock(true)}>
                Block
              </Button>
              {until && (
                <Button variant="secondary" disabled={busy} onClick={() => void withdraw()}>
                  Withdraw link
                </Button>
              )}
              <Button type="submit" busy={busy}>
                {isActive ? 'Make password link' : 'Make invitation link'}
              </Button>
            </>
          )}
        </div>
      </form>
    </Dialog>
  );
}
