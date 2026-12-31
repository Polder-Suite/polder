/** One workspace: its name, whether it is private, and who is in it. */
import { useState, type FormEvent } from 'react';
import {
  api,
  ApiError,
  Avatar,
  Button,
  Checkbox,
  Dialog,
  EmptyState,
  ErrorState,
  Icon,
  Link,
  LinkButton,
  Loaded,
  navigate,
  PageHeader,
  Select,
  TextField,
  useData,
  useSession,
  type Workspace,
} from '@polder/ui';
import { ROLE_OPTIONS, ROLE_WORDS, type Role } from '../roles';
import { PRIVATE_MEANS, WORKSPACES, workspacePath } from './WorkspacesPage';

interface Member {
  key: string;
  name: string;
  role: Role;
}

/** The body of `GET /v1/workspaces/{key}/members`. */
interface Members {
  items: Member[];
  can_manage: boolean;
  others: { key: string; name: string }[];
}

export function WorkspacePage({ workspaceKey }: { workspaceKey: string }) {
  const path = `${workspacePath(workspaceKey)}/members`;
  const found = useData(path, async (signal) => {
    const [all, members] = await Promise.all([
      api.all<Workspace>(WORKSPACES, { signal }),
      api.get<Members>(path, { signal }),
    ]);
    return { workspace: all.find((one) => one.key === workspaceKey), members };
  });
  const missing =
    (found.error instanceof ApiError && found.error.status === 404) || (found.data && !found.data.workspace);
  if (missing) {
    return (
      <>
        <PageHeader title="Workspace not found" />
        <EmptyState
          title="There is no such workspace"
          action={<LinkButton href="/workspaces">All workspaces</LinkButton>}
        />
      </>
    );
  }
  if (!found.data) {
    return (
      <>
        <PageHeader title="Workspace" />
        <Loaded data={found}>{() => null}</Loaded>
      </>
    );
  }
  const { workspace, members } = found.data;
  return (
    <>
      <p>
        <Link href="/workspaces">All workspaces</Link>
      </p>
      {found.error !== undefined && <ErrorState error={found.error} onRetry={() => void found.refetch()} />}
      <PageHeader title={workspace!.name}>
        {workspace!.private && <Icon name="lock" size={14} />}{' '}
        {workspace!.private ? `Private. ${PRIVATE_MEANS}` : 'Open. Everybody in the organisation can read it.'} Members
        change what is in it.{workspace!.archived && ' It is archived.'}
      </PageHeader>
      {members.can_manage && !workspace!.archived && (
        <Settings key={workspace!.key} workspace={workspace!} reload={found.refetch} />
      )}
      {!members.can_manage && (
        <p className="pl-muted">Only an admin of this workspace or of the organisation can change it.</p>
      )}
      <People workspace={workspace!} members={members} reload={found.refetch} />
    </>
  );
}

function Settings({ workspace, reload }: { workspace: Workspace; reload: () => Promise<void> }) {
  const [name, setName] = useState(workspace.name);
  const [hidden, setHidden] = useState(workspace.private ?? false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  const [saved, setSaved] = useState(false);
  const changed = name.trim() !== workspace.name || hidden !== (workspace.private ?? false);

  async function save(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(undefined);
    try {
      await api.put(workspacePath(workspace.key), { name: name.trim(), private: hidden });
      await reload();
      setSaved(true);
    } catch (caught) {
      setError(caught);
    }
    setBusy(false);
  }

  return (
    <form className="pl-panel pl-stack pl-narrow" aria-label="Settings" onSubmit={save} onChange={() => setSaved(false)}>
      {error !== undefined && <ErrorState error={error} />}
      <TextField label="Name" value={name} onChange={(event) => setName(event.target.value)} maxLength={100} required />
      <Checkbox
        label="Private"
        hint={PRIVATE_MEANS}
        checked={hidden}
        onChange={(event) => setHidden(event.target.checked)}
      />
      <div className="pl-actions">
        <span className="pl-muted" role="status">
          {saved && 'Saved.'}
        </span>
        <Button type="submit" variant="secondary" busy={busy} disabled={!changed}>
          Save
        </Button>
      </div>
    </form>
  );
}

/** A change to your own place in a private workspace, that is asked twice. */
type Leaving = { member: Member; role: Role | null };

function People({
  workspace,
  members,
  reload,
}: {
  workspace: Workspace;
  members: Members;
  reload: () => Promise<void>;
}) {
  const { person: own, can } = useSession();
  const admin = can('accounts:write');
  const [leaving, setLeaving] = useState<Leaving>();
  const [busy, setBusy] = useState<string>();
  const [error, setError] = useState<unknown>();
  const [news, setNews] = useState('');
  const memberPath = (key: string) => `${workspacePath(workspace.key)}/members/${encodeURIComponent(key)}`;

  /** `role` null removes. */
  async function change(member: { key: string; name: string }, role: Role | null, done: string) {
    setBusy(member.key);
    setError(undefined);
    setNews('');
    try {
      if (role === null) await api.delete(memberPath(member.key));
      else await api.put(memberPath(member.key), { role });
      setNews(done);
      setLeaving(undefined);
      // Without being in it, a private workspace is gone for you.
      if (role === null && member.key === own.key && workspace.private && !admin) return navigate('/workspaces');
    } catch (caught) {
      setLeaving(undefined);
      setError(caught);
    }
    await reload();
    setBusy(undefined);
  }

  function ask(member: Member, role: Role | null) {
    const losing = member.key === own.key && (role === null || member.role === 'admin');
    if (workspace.private && losing) return setLeaving({ member, role });
    void change(member, role, said(member.name, role));
  }

  const said = (name: string, role: Role | null) =>
    role === null ? `${name} is removed.` : `${name} is now ${role === 'admin' ? 'an admin' : 'a member'}.`;

  return (
    <section className="pl-stack" aria-labelledby="members">
      <div>
        <h2 id="members">Members</h2>
        <p className="pl-muted">
          An admin of a workspace renames it, manages its members and makes it private or open. Organisation admins can
          do all of that without being listed.
        </p>
      </div>
      <p className="pl-hidden" role="status">
        {news}
      </p>
      {error !== undefined && <ErrorState error={error} />}
      {members.items.length === 0 ? (
        <p>Nobody is a member.</p>
      ) : (
        <div className="pl-scroll">
          <table className="pl-table">
            <thead>
              <tr>
                <th scope="col">Name</th>
                <th scope="col">Role here</th>
                {members.can_manage && (
                  <th scope="col">
                    <span className="pl-hidden">Change</span>
                  </th>
                )}
              </tr>
            </thead>
            <tbody>
              {members.items.map((member) => (
                <tr key={member.key}>
                  <th scope="row">
                    <span className="pl-person">
                      <Avatar name={member.name} decorative />
                      {member.name}
                    </span>
                  </th>
                  <td>{ROLE_WORDS[member.role]}</td>
                  {members.can_manage && (
                    <td>
                      <div className="pl-table__actions">
                        <Button
                          variant="quiet"
                          busy={busy === member.key}
                          onClick={() => ask(member, member.role === 'admin' ? 'member' : 'admin')}
                        >
                          {member.role === 'admin' ? 'Make member' : 'Make admin'}
                          <span className="pl-hidden"> {member.name}</span>
                        </Button>
                        <Button variant="quiet" disabled={busy === member.key} onClick={() => ask(member, null)}>
                          Remove<span className="pl-hidden"> {member.name}</span>
                        </Button>
                      </div>
                    </td>
                  )}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {members.can_manage &&
        (members.others.length === 0 ? (
          <p className="pl-muted">Everybody in the organisation is a member.</p>
        ) : (
          <AddMember
            key={members.others.length}
            others={members.others}
            busy={busy !== undefined}
            onAdd={(person, role) => void change(person, role, `${person.name} is added.`)}
          />
        ))}
      <Dialog
        open={leaving !== undefined}
        title={leaving?.role === null ? `Leave ${workspace.name}?` : 'Give up your admin role?'}
        onClose={() => setLeaving(undefined)}
      >
        {leaving && (
          <div className="pl-stack">
            <p>
              {leaving.role === null
                ? admin
                  ? 'You are no longer listed. As an admin of the organisation you still see and manage it.'
                  : `${workspace.name} is private, so you will not see it anymore. Someone else has to add you again.`
                : admin
                  ? 'As an admin of the organisation you can still manage it.'
                  : `You stay a member, but you cannot manage ${workspace.name} anymore.`}
            </p>
            <div className="pl-actions">
              <Button variant="secondary" autoFocus onClick={() => setLeaving(undefined)}>
                Cancel
              </Button>
              <Button
                variant="danger"
                busy={busy === own.key}
                onClick={() => void change(leaving.member, leaving.role, said(leaving.member.name, leaving.role))}
              >
                {leaving.role === null ? 'Remove me' : 'Give up admin role'}
              </Button>
            </div>
          </div>
        )}
      </Dialog>
    </section>
  );
}

function AddMember({
  others,
  busy,
  onAdd,
}: {
  others: Members['others'];
  busy: boolean;
  onAdd: (person: { key: string; name: string }, role: Role) => void;
}) {
  const [key, setKey] = useState('');
  const [role, setRole] = useState<Role>('member');
  function add(event: FormEvent) {
    event.preventDefault();
    const person = others.find((one) => one.key === key);
    if (person) onAdd(person, role);
  }
  return (
    <form className="pl-stack pl-narrow" aria-label="Add a member" onSubmit={add}>
      <Select
        label="Add someone of the organisation"
        placeholder="Choose a person"
        value={key}
        onChange={(event) => setKey(event.target.value)}
        options={others.map((one) => ({ value: one.key, label: `${one.name} (${one.key})` }))}
        required
      />
      <Select
        label="Role here"
        value={role}
        onChange={(event) => setRole(event.target.value as Role)}
        options={ROLE_OPTIONS}
      />
      <div className="pl-actions">
        <Button type="submit" variant="secondary" busy={busy}>
          Add member
        </Button>
      </div>
    </form>
  );
}
