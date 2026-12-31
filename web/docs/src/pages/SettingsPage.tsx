import { useState, type FormEvent } from 'react';
import {
  api,
  Banner,
  Button,
  Checkbox,
  ErrorState,
  navigate,
  PageHeader,
  Select,
  TextArea,
  TextField,
  useSession,
} from '@polder/ui';
import { isConflict, spacePath, useSpaces, type Space } from '../data';
import { useDraft } from '../draft';

const WORDS = { name: 'name', description: 'description', agents: 'choice for agents' };

export function SettingsPage({ space: first }: { space: Space }) {
  const canWrite = useSession().can('spaces:write');
  const spaces = useSpaces();
  const [saved, setSaved] = useState<Space>();
  // The newest we know of.
  const space = [first, spaces.data?.find((one) => one.key === first.key), saved]
    .filter((one): one is Space => one !== undefined && one.key === first.key)
    .reduce((newest, one) => (one.version > newest.version ? one : newest));
  const current = {
    name: space.name,
    description: space.description ?? '',
    agents: String(space.agents_edit_directly),
  };
  const draft = useDraft(current);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  const [done, setDone] = useState(false);

  async function save(event: FormEvent) {
    event.preventDefault();
    if (draft.conflicts.length > 0) return;
    setBusy(true);
    setError(undefined);
    const body = {
      name: draft.value('name').trim(),
      description: draft.value('description').trim() || null,
      agents_edit_directly: draft.value('agents') === 'true',
    };
    try {
      setSaved(await api.put<Space>(spacePath(space.key), body, { ifMatch: `"${space.version}"` }));
      draft.clear();
      setDone(true);
      void spaces.refetch();
    } catch (caught) {
      setError(caught);
      if (isConflict(caught)) await spaces.refetch();
    }
    setBusy(false);
  }

  const set = (field: keyof typeof current, value: string) => {
    setDone(false);
    draft.set(field, value);
  };

  return (
    <>
      <PageHeader title="Space settings">
        The key <span className="pl-key">{space.key}</span> cannot be changed.
        {!canWrite && ' You can look, but not change these.'}
      </PageHeader>
      <div className="dc-choose">
        <Select
          label="Space"
          value={space.key}
          onChange={(event) => navigate(`/settings?space=${encodeURIComponent(event.target.value)}`)}
          options={(spaces.data ?? [space]).map((one) => ({ value: one.key, label: one.name }))}
        />
      </div>
      <form className="pl-stack dc-form" onSubmit={save}>
        <div role="status">{done && <Banner tone="success">Saved.</Banner>}</div>
        {isConflict(error) ? (
          <Banner tone="warning" title="Someone else changed these settings.">
            Nothing was saved. Check your changes and save again.
          </Banner>
        ) : (
          error !== undefined && <ErrorState error={error} />
        )}
        {draft.conflicts.map((field) => (
          <Banner key={field} tone="warning" title={`Someone else changed the ${WORDS[field]}.`}>
            <p className="dc-wrap">It is now saved as: {field === 'agents' ? (current.agents === 'true' ? 'on' : 'off') : current[field] || 'nothing'}</p>
            <div className="pl-row">
              <Button variant="secondary" onClick={() => draft.useTheirs(field)}>
                Use theirs<span className="pl-hidden"> for the {WORDS[field]}</span>
              </Button>
              <Button variant="secondary" onClick={() => draft.rebase(field, draft.value(field))}>
                Keep mine<span className="pl-hidden"> for the {WORDS[field]}</span>
              </Button>
            </div>
          </Banner>
        ))}
        <TextField
          label="Name"
          value={draft.value('name')}
          onChange={(event) => set('name', event.target.value)}
          readOnly={!canWrite}
          maxLength={100}
          required
        />
        <TextArea
          label="Description"
          hint="What belongs in this space."
          value={draft.value('description')}
          onChange={(event) => set('description', event.target.value)}
          readOnly={!canWrite}
          maxLength={1000}
        />
        <Checkbox
          label="Agents may change pages directly"
          hint="Off: an agent can write new pages, and only suggests changes to pages that exist. A person accepts or rejects them. On: an agent can also change the pages of this space and restore revisions, without anyone looking first. It can never accept a suggestion, archive a page or change these settings."
          checked={draft.value('agents') === 'true'}
          disabled={!canWrite}
          onChange={(event) => set('agents', String(event.target.checked))}
        />
        {canWrite && (
          <div className="pl-row">
            <Button type="submit" busy={busy} disabled={draft.changed.length === 0 || draft.conflicts.length > 0}>
              Save
            </Button>
          </div>
        )}
      </form>
    </>
  );
}
