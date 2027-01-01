import { useState, type FormEvent } from 'react';
import {
  api,
  browser,
  Button,
  Checkbox,
  Dialog,
  ErrorState,
  formatDateTime,
  Loaded,
  Select,
  ShownOnce,
  Time,
  useData,
  withBase,
  type Person,
  type Workspace,
} from '@polder/ui';
import { ROLE_MEANS, ROLE_OPTIONS, type Role } from '../roles';
import { useProvider } from '../provider';
import { INVITATION_PATH } from './InvitationScreen';

/** The body of `PUT /v1/people/{key}/sign-in-link`. */
interface NewLink {
  secret: string;
  expires_at: string;
}

function invitationLink(secret: string): string {
  return `${window.location.origin}${withBase(INVITATION_PATH)}#${secret}`;
}

/** Invites someone to Hub, changes their role, or blocks or unblocks them. */
export function InviteDialog({
  person,
  role,
  self,
  blocked,
  unlinked,
  onClose,
  onChanged,
}: {
  person: Person;
  /** The role of an account. Not there for someone without one. */
  role?: Role;
  /** This is you, so only the role can change. */
  self: boolean;
  blocked: boolean;
  /** Has an account from before, and no account at the sign-in provider linked to it. */
  unlinked: boolean;
  onClose: () => void;
  /** Runs after every try, because someone else may have changed it too. */
  onChanged: () => void;
}) {
  const providerName = useProvider()?.name ?? 'sign-in';
  const [link, setLink] = useState<NewLink>();
  const [confirmingBlock, setConfirmingBlock] = useState(false);
  const [newRole, setNewRole] = useState<Role>('member');
  const [picked, setPicked] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  const path = `/v1/people/${encodeURIComponent(person.key)}/sign-in-link`;
  const blockPath = `/v1/people/${encodeURIComponent(person.key)}/block`;
  const hasAccount = person.sign_in === 'active';
  const inviting = !hasAccount && !blocked;
  const workspaces = useData(inviting ? '/v1/workspaces' : null, (signal) =>
    api.all<Workspace>('/v1/workspaces', { signal }),
  );
  const open = workspaces.data?.filter((workspace) => !workspace.archived);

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
    // An account that exists keeps what it may do, so there is nothing to send then.
    const body = hasAccount
      ? {}
      : {
          role: newRole,
          // With one workspace there is nothing to choose, and it is that one.
          workspaces: open!.length > 1 ? picked : open!.map((workspace) => workspace.key),
        };
    void run(async () => setLink(await api.put<NewLink>(path, body)));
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
          value={invitationLink(link.secret)}
          hint={`Works once, until ${formatDateTime(link.expires_at)}. You cannot see it again after this.`}
          onDone={onClose}
        >
          Send this link to {person.name} privately. Whoever opens it can log in with their {providerName} account as{' '}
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
            {person.name} is signed out of Polder Hub and cannot sign in to any product anymore. Their open
            sessions and personal or agent API tokens stop working in products on the next check. Open invitation
            links that they made stop working.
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

  if (self) {
    return (
      <Dialog open title="Your role" onClose={onClose}>
        {role && <RoleForm person={person} role={role} self onClose={onClose} onChanged={onChanged} />}
      </Dialog>
    );
  }

  const until = person.link_expires_at && <Time value={person.link_expires_at} />;
  const linking = !hasAccount || unlinked;
  return (
    <Dialog
      open
      title={person.sign_in === 'none' ? `Invite ${person.name}` : `Sign-in of ${person.name}`}
      onClose={onClose}
    >
      <div className="pl-stack">
        {hasAccount && !blocked && role && (
          <RoleForm person={person} role={role} onClose={onClose} onChanged={onChanged} />
        )}
        <form className="pl-stack" onSubmit={makeLink}>
          {error !== undefined && <ErrorState error={error} />}
          {blocked ? (
            <p>
              {person.name} is blocked and cannot sign in to Polder Hub or any product. Unblock them to allow
              sign-in again.
            </p>
          ) : (
            <>
              {hasAccount && !unlinked && <p>{person.name} has an account and logs in with {providerName}.</p>}
              {unlinked && (
                <p>
                  {person.name} has an account but no {providerName} account is linked to it, so they cannot log in. A link
                  lets them link one. What they may do stays the same.
                </p>
              )}
              {until && <p>There is an open link until {until}. A new link replaces it.</p>}
              {linking && <p>Nothing is sent. You get the link here, to pass on yourself.</p>}
              {inviting && (
                <>
                  <Select
                    label="Role in the organisation"
                    hint={ROLE_MEANS[newRole]}
                    value={newRole}
                    onChange={(event) => setNewRole(event.target.value as Role)}
                    options={ROLE_OPTIONS}
                  />
                  <Loaded data={workspaces}>
                    {(all) => (
                      <Membership
                        name={person.name}
                        role={newRole}
                        open={all.filter((workspace) => !workspace.archived)}
                        picked={picked}
                        onPick={setPicked}
                      />
                    )}
                  </Loaded>
                </>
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
                {linking && (
                  <Button type="submit" busy={busy} disabled={!hasAccount && open === undefined}>
                    Make invitation link
                  </Button>
                )}
              </>
            )}
          </div>
        </form>
      </div>
    </Dialog>
  );
}

/** Which workspaces someone new becomes a member of. */
function Membership({
  name,
  role,
  open,
  picked,
  onPick,
}: {
  name: string;
  role: Role;
  open: Workspace[];
  picked: string[];
  onPick: (keys: string[]) => void;
}) {
  // With one workspace that one is filled in.
  if (open.length < 2) return null;
  return (
    <>
      <fieldset className="pl-checks">
        <legend>Workspaces they are a member of</legend>
        {open.map((workspace) => (
          <Checkbox
            key={workspace.key}
            label={workspace.name}
            hint={workspace.private ? 'Private' : undefined}
            checked={picked.includes(workspace.key)}
            onChange={(event) =>
              onPick(event.target.checked ? [...picked, workspace.key] : picked.filter((key) => key !== workspace.key))
            }
          />
        ))}
      </fieldset>
      <p className="pl-muted" role="status">
        {picked.length > 0
          ? ''
          : role === 'admin'
            ? 'No workspace is chosen. As an admin they can change every workspace anyway.'
            : `No workspace is chosen. ${name} can read the open ones, but change nothing until someone adds them.`}
      </p>
    </>
  );
}

function RoleForm({
  person,
  role,
  self = false,
  onClose,
  onChanged,
}: {
  person: Person;
  role: Role;
  self?: boolean;
  onClose: () => void;
  onChanged: () => void;
}) {
  const [chosen, setChosen] = useState<Role>(role);
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();

  async function save(event: FormEvent) {
    event.preventDefault();
    // Only another admin can give it back, so ask once more.
    if (self && chosen === 'member' && !confirming) return setConfirming(true);
    setBusy(true);
    setError(undefined);
    try {
      await api.put(`/v1/people/${encodeURIComponent(person.key)}/role`, { role: chosen });
      // What you may do here changed, so the app starts again.
      if (self) return browser.go(withBase('/'));
      onClose();
    } catch (caught) {
      setError(caught);
      setConfirming(false);
      setBusy(false);
    }
    onChanged();
  }

  return (
    <form className="pl-stack" onSubmit={save}>
      {error !== undefined && <ErrorState error={error} />}
      <Select
        label="Role in the organisation"
        hint={ROLE_MEANS[chosen]}
        value={chosen}
        onChange={(event) => {
          setChosen(event.target.value as Role);
          setConfirming(false);
        }}
        options={ROLE_OPTIONS}
      />
      {confirming && (
        <p role="alert">
          You will not be able to manage people and workspaces anymore. Another admin has to give the role back.
        </p>
      )}
      <div className="pl-actions">
        <Button type="submit" variant={confirming ? 'danger' : 'secondary'} busy={busy} disabled={chosen === role}>
          {confirming ? 'Give up my admin role' : 'Save role'}
        </Button>
      </div>
    </form>
  );
}
