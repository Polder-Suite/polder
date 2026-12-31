import { useState, type FormEvent } from 'react';
import {
  api,
  Banner,
  Button,
  Checkbox,
  EmptyState,
  ErrorState,
  Loaded,
  navigate,
  PageHeader,
  Select,
  useData,
  useSearch,
  useSession,
  useWorkspaces,
} from '@polder/ui';
import { settingsPath, type Settings } from '../data';

export function SettingsPage() {
  const { all, open, many, chosen } = useWorkspaces();
  const asked = useSearch().get('workspace');
  // The one asked for, the chosen one, or the first. With one workspace there is only that.
  const key = many ? (all.find((one) => one.key === asked)?.key ?? chosen ?? open[0]?.key) : open[0]?.key;
  return (
    <>
      <PageHeader title="Agent settings">What agents may do with the pages in Docs.</PageHeader>
      {many && (
        <div className="dc-choose">
          <Select
            label="Workspace"
            value={key}
            onChange={(event) => navigate(`/settings?workspace=${encodeURIComponent(event.target.value)}`)}
            options={all.map((one) => ({ value: one.key, label: one.archived ? `${one.name} (archived)` : one.name }))}
          />
        </div>
      )}
      {key === undefined ? (
        <EmptyState title="These settings cannot be shown">The workspaces could not be loaded.</EmptyState>
      ) : (
        <WorkspaceSettings key={key} workspace={key} />
      )}
    </>
  );
}

function WorkspaceSettings({ workspace }: { workspace: string }) {
  const path = settingsPath(workspace);
  const settings = useData(path, (signal) => api.get<Settings>(path, { signal }));
  return <Loaded data={settings}>{(found) => <AgentsForm key={found.workspace} settings={found} />}</Loaded>;
}

function AgentsForm({ settings }: { settings: Settings }) {
  const canWrite = useSession().can('spaces:write');
  const { many } = useWorkspaces();
  const [saved, setSaved] = useState(settings.agents_edit_directly);
  const [chosen, setChosen] = useState(saved);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  const [done, setDone] = useState(false);

  async function save(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(undefined);
    try {
      await api.put(settingsPath(settings.workspace), { agents_edit_directly: chosen });
      setSaved(chosen);
      setDone(true);
    } catch (caught) {
      setError(caught);
    }
    setBusy(false);
  }

  return (
    <form className="pl-stack dc-form" onSubmit={save}>
      <div role="status">{done && <Banner tone="success">Saved.</Banner>}</div>
      {error !== undefined && <ErrorState error={error} />}
      <Checkbox
        label="Agents may change pages directly"
        hint={`Off: an agent can write new pages, and only suggests changes to pages that exist. A person accepts or rejects them. On: an agent can also change ${many ? 'the pages of this workspace' : 'pages'} and restore revisions, without anyone looking first. It can never accept a suggestion, archive a page or change these settings.`}
        checked={chosen}
        disabled={!canWrite}
        onChange={(event) => {
          setDone(false);
          setChosen(event.target.checked);
        }}
      />
      {canWrite && (
        <div className="pl-row">
          <Button type="submit" busy={busy} disabled={chosen === saved}>
            Save
          </Button>
        </div>
      )}
    </form>
  );
}
