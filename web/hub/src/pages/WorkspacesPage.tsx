/** The workspaces of the organisation. Only Hub makes and changes them. */
import { useState, type FormEvent } from 'react';
import {
  api,
  ApiError,
  Banner,
  Button,
  Dialog,
  ErrorState,
  KEY_PATTERN,
  Loaded,
  PageHeader,
  suggestKey,
  TextField,
  useData,
  useSession,
  type Workspace,
} from '@polder/ui';

const PATH = '/v1/workspaces';
const workspacePath = (key: string) => `${PATH}/${encodeURIComponent(key)}`;

export function WorkspacesPage() {
  const canManage = useSession().can('accounts:write');
  const found = useData(PATH, (signal) => api.all<Workspace>(PATH, { signal }));
  // `null` is closed and `'new'` makes one.
  const [editing, setEditing] = useState<Workspace | 'new' | null>(null);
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
            <th scope="col">
              <span className="pl-hidden">Change</span>
            </th>
          </tr>
        </thead>
        <tbody>
          {workspaces.map((workspace) => (
            <tr key={workspace.key}>
              <th scope="row">{workspace.name}</th>
              <td className="pl-key">{workspace.key}</td>
              <td>
                {canManage && (
                  <div className="pl-table__actions">
                    {!archived && (
                      <Button variant="secondary" onClick={() => setEditing(workspace)}>
                        Rename<span className="pl-hidden"> {workspace.name}</span>
                      </Button>
                    )}
                    <Button
                      variant="quiet"
                      busy={busy === workspace.key}
                      onClick={() => void setArchived(workspace, !archived)}
                    >
                      {archived ? 'Restore' : 'Archive'}
                      <span className="pl-hidden"> {workspace.name}</span>
                    </Button>
                  </div>
                )}
              </td>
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
          canManage && (
            <Button icon="plus" onClick={() => setEditing('new')}>
              New workspace
            </Button>
          )
        }
      >
        A workspace holds work that belongs together, across all products.
        {!canManage && ' Only people who manage Hub can change them.'}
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
      <Dialog
        open={editing !== null}
        title={editing === 'new' ? 'New workspace' : 'Rename workspace'}
        onClose={() => setEditing(null)}
      >
        {editing !== null && (
          <WorkspaceForm
            workspace={editing === 'new' ? undefined : editing}
            onCancel={() => setEditing(null)}
            onSaved={(name) => {
              setEditing(null);
              setError(undefined);
              setNews(`${name} is saved.`);
              void found.refetch();
            }}
          />
        )}
      </Dialog>
    </>
  );
}

function WorkspaceForm({ workspace, onCancel, onSaved }: {
  /** Leave out to make one. */
  workspace?: Workspace;
  onCancel: () => void;
  onSaved: (name: string) => void;
}) {
  const [name, setName] = useState(workspace?.name ?? '');
  const [typedKey, setKey] = useState<string>();
  const [busy, setBusy] = useState(false);
  const [taken, setTaken] = useState<string>();
  const [error, setError] = useState<unknown>();
  const key = workspace?.key ?? typedKey ?? suggestKey(name);

  async function save(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(undefined);
    try {
      // Saving under a key that exists would rename that workspace, so look first.
      if (!workspace && (await api.all<Workspace>(PATH)).some((other) => other.key === key)) {
        setTaken(key);
        setBusy(false);
        return;
      }
      await api.put(workspacePath(key), { name: name.trim() });
      onSaved(name.trim());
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
        hint={workspace ? 'A key cannot be changed.' : 'Lowercase letters, digits, hyphens and underscores. It cannot be changed after saving.'}
        error={taken === key ? 'A workspace already has this key. Choose another one.' : undefined}
        value={key}
        onChange={(event) => setKey(event.target.value)}
        readOnly={Boolean(workspace)}
        pattern={KEY_PATTERN}
        required
      />
      <div className="pl-actions">
        <Button variant="secondary" onClick={onCancel}>
          Cancel
        </Button>
        <Button type="submit" busy={busy}>
          {workspace ? 'Save' : 'Make workspace'}
        </Button>
      </div>
    </form>
  );
}
