/** The workspaces of the organisation. Only Hub makes and changes them. */
import { useState, type FormEvent } from 'react';
import {
  api,
  ApiError,
  Banner,
  Button,
  Checkbox,
  Dialog,
  ErrorState,
  Icon,
  KEY_PATTERN,
  Link,
  Loaded,
  navigate,
  PageHeader,
  suggestKey,
  TextField,
  useData,
  useSession,
  type Workspace,
} from '@polder/ui';

export const WORKSPACES = '/v1/workspaces';
export const workspacePath = (key: string) => `${WORKSPACES}/${encodeURIComponent(key)}`;
export const PRIVATE_MEANS = 'Only its members and organisation admins see that it exists.';

export function Lock({ workspace }: { workspace: Workspace }) {
  return workspace.private ? <Icon name="lock" size={14} label="Private" /> : null;
}

export function WorkspacesPage() {
  const admin = useSession().can('accounts:write');
  const found = useData(WORKSPACES, (signal) => api.all<Workspace>(WORKSPACES, { signal }));
  const [making, setMaking] = useState(false);
  const [busy, setBusy] = useState<string>();
  const [error, setError] = useState<unknown>();
  const [news, setNews] = useState('');

  async function setArchived(workspace: Workspace, archived: boolean) {
    setBusy(workspace.key);
    setError(undefined);
    setNews('');
    try {
      await api.post(`${workspacePath(workspace.key)}/${archived ? 'archive' : 'restore'}`);
      setNews(archived ? `${workspace.name} is archived.` : `${workspace.name} is restored.`);
    } catch (caught) {
      setError(caught);
    }
    await found.refetch();
    setBusy(undefined);
  }

  const table = (workspaces: Workspace[], archived: boolean) => (
    <div className="pl-scroll">
      <table className="pl-table">
        <thead>
          <tr>
            <th scope="col">Name</th>
            <th scope="col">Key</th>
            {admin && (
              <th scope="col">
                <span className="pl-hidden">Change</span>
              </th>
            )}
          </tr>
        </thead>
        <tbody>
          {workspaces.map((workspace) => (
            <tr key={workspace.key}>
              <th scope="row">
                <span className="pl-row">
                  <Link href={`/workspaces/${encodeURIComponent(workspace.key)}`}>{workspace.name}</Link>
                  <Lock workspace={workspace} />
                </span>
              </th>
              <td className="pl-key">{workspace.key}</td>
              {admin && (
                <td>
                  <div className="pl-table__actions">
                    <Button
                      variant="quiet"
                      busy={busy === workspace.key}
                      onClick={() => void setArchived(workspace, !archived)}
                    >
                      {archived ? 'Restore' : 'Archive'}
                      <span className="pl-hidden"> {workspace.name}</span>
                    </Button>
                  </div>
                </td>
              )}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );

  return (
    <>
      <PageHeader
        title="Workspaces"
        actions={
          admin && (
            <Button icon="plus" onClick={() => setMaking(true)}>
              New workspace
            </Button>
          )
        }
      >
        A workspace holds work that belongs together, across all products. Open one to see who is in it.
      </PageHeader>
      <p className="pl-hidden" role="status">
        {news}
      </p>
      {error instanceof ApiError && error.code === 'last_workspace' ? (
        <Banner tone="danger" title="This is the only workspace that is not archived.">
          Make or restore another one first.
        </Banner>
      ) : (
        error !== undefined && <ErrorState error={error} />
      )}
      <Loaded data={found}>
        {(all) => {
          const archived = all.filter((workspace) => workspace.archived);
          return (
            <>
              {table(all.filter((workspace) => !workspace.archived), false)}
              {archived.length > 0 && (
                <section className="pl-stack" aria-labelledby="archived">
                  <div>
                    <h2 id="archived">Archived</h2>
                    <p className="pl-muted">What is in them stays and can be read. Nothing new goes in.</p>
                  </div>
                  {table(archived, true)}
                </section>
              )}
            </>
          );
        }}
      </Loaded>
      <Dialog open={making} title="New workspace" onClose={() => setMaking(false)}>
        {making && <NewWorkspaceForm onCancel={() => setMaking(false)} />}
      </Dialog>
    </>
  );
}

function NewWorkspaceForm({ onCancel }: { onCancel: () => void }) {
  const [name, setName] = useState('');
  const [typedKey, setKey] = useState<string>();
  const [hidden, setHidden] = useState(false);
  const [busy, setBusy] = useState(false);
  const [taken, setTaken] = useState<string>();
  const [error, setError] = useState<unknown>();
  const key = typedKey ?? suggestKey(name);

  async function save(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(undefined);
    try {
      // Saving under a key that exists would rename that workspace, so look first.
      if ((await api.all<Workspace>(WORKSPACES)).some((other) => other.key === key)) {
        setTaken(key);
        setBusy(false);
        return;
      }
      await api.put(workspacePath(key), { name: name.trim(), private: hidden });
      // On to it, to add the people.
      navigate(`/workspaces/${encodeURIComponent(key)}`);
    } catch (caught) {
      setError(caught);
      setBusy(false);
    }
  }

  return (
    <form className="pl-stack" onSubmit={save}>
      {error !== undefined && <ErrorState error={error} />}
      <TextField label="Name" value={name} onChange={(event) => setName(event.target.value)} maxLength={100} required />
      <TextField
        label="Key"
        hint="Lowercase letters, digits, hyphens and underscores. It cannot be changed after saving."
        error={taken === key ? 'A workspace already has this key. Choose another one.' : undefined}
        value={key}
        onChange={(event) => setKey(event.target.value)}
        pattern={KEY_PATTERN}
        required
      />
      <Checkbox
        label="Private"
        hint={PRIVATE_MEANS}
        checked={hidden}
        onChange={(event) => setHidden(event.target.checked)}
      />
      <div className="pl-actions">
        <Button variant="secondary" onClick={onCancel}>
          Cancel
        </Button>
        <Button type="submit" busy={busy}>
          Make workspace
        </Button>
      </div>
    </form>
  );
}
