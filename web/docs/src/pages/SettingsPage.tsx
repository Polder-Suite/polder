import { useState, type FormEvent } from 'react';
import { api, Banner, Button, Checkbox, ErrorState, Loaded, navigate, PageHeader, Select, useData, useSession } from '@polder/ui';
import { settingsPath, useSpaces, type Settings, type Space } from '../data';

export function SettingsPage({ space }: { space: Space }) {
  const spaces = useSpaces();
  const path = settingsPath(space.key);
  const settings = useData(path, (signal) => api.get<Settings>(path, { signal }));
  return (
    <>
      <PageHeader title="Workspace settings">What Docs keeps about a workspace. Workspaces are made in Polder Hub.</PageHeader>
      <div className="dc-choose">
        <Select
          label="Workspace"
          value={space.key}
          onChange={(event) => navigate(`/settings?workspace=${encodeURIComponent(event.target.value)}`)}
          options={(spaces.data ?? [space]).map((one) => ({ value: one.key, label: one.name }))}
        />
      </div>
      <Loaded data={settings}>{(found) => <AgentsForm key={found.workspace} settings={found} />}</Loaded>
    </>
  );
}

function AgentsForm({ settings }: { settings: Settings }) {
  const canWrite = useSession().can('spaces:write');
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
        hint="Off: an agent can write new pages, and only suggests changes to pages that exist. A person accepts or rejects them. On: an agent can also change the pages of this workspace and restore revisions, without anyone looking first. It can never accept a suggestion, archive a page or change these settings."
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
