import { forwardRef, useState, type FormEvent } from 'react';
import { api, Banner, Button, ErrorState, formatDateTime, Select, TextArea } from '@polder/ui';
import { STATUS_WORDS, useAttempt } from '../common';
import type { Audience, IncidentEntry, IncidentStatus } from '../model';

export const AUDIENCES = [
  { value: 'internal', label: 'Internal, for the team' },
  { value: 'public', label: 'Public, for customers' },
];

export function PublicNotice({ audience }: { audience: Audience }) {
  if (audience !== 'public') return null;
  return (
    <Banner tone="warning" title="Nothing is published.">
      There is no status page yet. A public update is stored and marked public, and is sent nowhere.
    </Banner>
  );
}

export const UpdateForm = forwardRef<
  HTMLTextAreaElement,
  {
    path: string;
    status: IncidentStatus;
    correcting: IncidentEntry | undefined;
    onStopCorrecting: () => void;
    onPosted: () => Promise<void>;
  }
>(function UpdateForm({ path, status, correcting, onStopCorrecting, onPosted }, ref) {
  const [text, setText] = useState('');
  const [next, setNext] = useState<IncidentStatus | ''>('');
  const [audience, setAudience] = useState<Audience>('internal');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  const attempt = useAttempt();
  const open = status !== 'resolved';

  async function post(event: FormEvent) {
    event.preventDefault();
    const body = {
      text: text.trim(),
      status: (open && next) || undefined,
      audience,
      corrects: correcting?.id ?? undefined,
    };
    setBusy(true);
    setError(undefined);
    try {
      await api.post(`${path}/updates`, body, { idempotencyKey: attempt.key(body) });
      attempt.done();
      setText('');
      setNext('');
      setAudience('internal');
      onStopCorrecting();
      await onPosted();
    } catch (caught) {
      attempt.failed(caught);
      setError(caught);
      await onPosted();
    }
    setBusy(false);
  }

  return (
    <form className="oc-panel" onSubmit={post} aria-labelledby="update">
      <h2 id="update">Add an update</h2>
      {error !== undefined && <ErrorState error={error} />}
      {correcting && (
        <div className="pl-row">
          <p className="oc-grow">Correcting the entry of {formatDateTime(correcting.at)}. The original stays.</p>
          <Button variant="quiet" onClick={onStopCorrecting}>
            Cancel correction
          </Button>
        </div>
      )}
      <TextArea
        ref={ref}
        label="Update"
        hint={open ? 'What changed, and why.' : 'The incident is resolved. An update no longer changes the status.'}
        value={text}
        onChange={(event) => setText(event.target.value)}
        maxLength={10000}
        required
      />
      <div className="oc-fields">
        {open && (
          <Select
            label="Status"
            value={next}
            onChange={(event) => setNext(event.target.value as IncidentStatus | '')}
          >
            <option value="">No change ({STATUS_WORDS[status]})</option>
            {(['investigating', 'fixing', 'monitoring'] as const).map((value) => (
              <option key={value} value={value}>
                {STATUS_WORDS[value]}
              </option>
            ))}
          </Select>
        )}
        <Select
          label="Audience"
          value={audience}
          onChange={(event) => setAudience(event.target.value as Audience)}
          options={AUDIENCES}
        />
      </div>
      <PublicNotice audience={audience} />
      <div className="pl-actions">
        <Button type="submit" busy={busy}>
          Post update
        </Button>
      </div>
    </form>
  );
});
