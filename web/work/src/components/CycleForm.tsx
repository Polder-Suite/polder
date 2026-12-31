import { useState, type FormEvent } from 'react';
import { api, Banner, ErrorState, TextArea, TextField } from '@polder/ui';
import { etagOf, isConflict, projectPath, useAttempt, type Cycle } from '../data';
import { useDraft } from '../draft';
import { Actions, Conflict } from '../parts';

const LABELS = { name: 'name', goal: 'goal', starts_on: 'start date', ends_on: 'end date' };

export function CycleForm({ project, cycle, onReload, onCancel, onSaved }: {
  project: string;
  /** Leave out to make one. */
  cycle?: Cycle;
  onReload: () => Promise<void>;
  onCancel: () => void;
  onSaved: () => void;
}) {
  const current = {
    name: cycle?.name ?? '',
    goal: cycle?.goal ?? '',
    starts_on: cycle?.starts_on ?? '',
    ends_on: cycle?.ends_on ?? '',
  };
  const draft = useDraft(current);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  const attempt = useAttempt();

  async function save(event: FormEvent) {
    event.preventDefault();
    if (draft.conflicts.length > 0) return;
    if (cycle && draft.changed.length === 0) return onCancel();
    setBusy(true);
    setError(undefined);
    const base = `${projectPath(project)}/cycles`;
    try {
      if (cycle) {
        const body = Object.fromEntries(
          draft.changed.map((field) => [field, field === 'goal' ? draft.value(field).trim() || null : draft.value(field)]),
        );
        await api.patch(`${base}/${encodeURIComponent(cycle.id)}`, body, { ifMatch: etagOf(cycle.version) });
      } else {
        const body = {
          name: draft.value('name').trim(),
          goal: draft.value('goal').trim() || undefined,
          starts_on: draft.value('starts_on'),
          ends_on: draft.value('ends_on'),
        };
        await api.post(base, body, { idempotencyKey: attempt.key(body) });
      }
      onSaved();
    } catch (caught) {
      attempt.failed(caught);
      if (isConflict(caught)) await onReload();
      setError(caught);
      setBusy(false);
    }
  }

  return (
    <form className="pl-stack" onSubmit={save}>
      {isConflict(error) ? (
        <Banner tone="warning" title="Someone else changed this cycle while you were editing.">
          Nothing was saved. Your changes are still here. Check them and save again.
        </Banner>
      ) : (
        error !== undefined && <ErrorState error={error} />
      )}
      {draft.conflicts.map((field) => (
        <Conflict
          key={field}
          field={LABELS[field]}
          theirs={current[field] || 'Nothing'}
          onTheirs={() => draft.useTheirs(field)}
          onMine={() => draft.keepMine(field)}
        />
      ))}
      <TextField
        label="Name"
        value={draft.value('name')}
        onChange={(event) => draft.set('name', event.target.value)}
        maxLength={100}
        required
      />
      <TextArea
        label="Goal (optional)"
        value={draft.value('goal')}
        onChange={(event) => draft.set('goal', event.target.value)}
        maxLength={1000}
      />
      <div className="wk-pair">
        <TextField
          label="Starts on"
          type="date"
          value={draft.value('starts_on')}
          onChange={(event) => draft.set('starts_on', event.target.value)}
          required
        />
        <TextField
          label="Ends on"
          type="date"
          min={draft.value('starts_on')}
          value={draft.value('ends_on')}
          onChange={(event) => draft.set('ends_on', event.target.value)}
          required
        />
      </div>
      <Actions busy={busy} label={cycle ? 'Save' : 'Make cycle'} disabled={draft.conflicts.length > 0} onCancel={onCancel} />
    </form>
  );
}
