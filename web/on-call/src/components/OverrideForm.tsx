import { useRef, useState, type FormEvent } from 'react';
import { api, Button, ErrorState, formatDate, formatTime, newIdempotencyKey, Select, TextField } from '@polder/ui';
import { useMembers } from '../common';
import { fromLocal, offsetName, toLocal, type Zoned } from '../zone';

/** What the server gets, in words, so that a clock change is not a surprise. */
function explain(zoned: Zoned | null, timeZone: string): string {
  if (!zoned) return `In ${timeZone} time.`;
  const { instant, problem } = zoned;
  const result = `${formatDate(instant, { timeZone })} ${formatTime(instant, { timeZone })} (${offsetName(instant, timeZone)})`;
  if (problem === 'skipped') return `The clock skips this time, so it becomes ${result}.`;
  if (problem === 'twice') return `The clock shows this time twice. The first one is used: ${result}.`;
  return `${result}.`;
}

export function OverrideForm({
  scheduleId,
  workspace,
  timeZone,
  onSaved,
  onCancel,
}: {
  scheduleId: string;
  workspace: string | undefined;
  timeZone: string;
  onSaved: () => void;
  onCancel: () => void;
}) {
  const people = useMembers(workspace);
  const [person, setPerson] = useState('');
  const [from, setFrom] = useState(() => `${toLocal(new Date(), timeZone).slice(0, 13)}:00`);
  const [until, setUntil] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  const [tried, setTried] = useState(false);
  const attempt = useRef({ body: '', key: '' });
  const start = fromLocal(from, timeZone);
  const end = fromLocal(until, timeZone);
  const backwards = start && end && end.instant <= start.instant;

  async function save(event: FormEvent) {
    event.preventDefault();
    setTried(true);
    if (!person || !start || !end || backwards) return;
    const body = { person, from: start.instant.toISOString(), until: end.instant.toISOString() };
    const text = JSON.stringify(body);
    if (attempt.current.body !== text) attempt.current = { body: text, key: newIdempotencyKey() };
    setBusy(true);
    setError(undefined);
    try {
      await api.post(`/v1/schedules/${encodeURIComponent(scheduleId)}/overrides`, body, {
        idempotencyKey: attempt.current.key,
      });
      onSaved();
    } catch (caught) {
      setError(caught);
      setBusy(false);
    }
  }

  return (
    <form className="pl-stack" onSubmit={save} noValidate>
      {error !== undefined && <ErrorState error={error} />}
      <p>Someone takes over for a while. Times are in the time zone of the schedule, {timeZone}.</p>
      <Select
        label="Person"
        value={person}
        error={tried && !person ? 'Choose who takes over.' : undefined}
        onChange={(event) => setPerson(event.target.value)}
      >
        <option value="">Choose a person</option>
        {people.filter((each) => !each.deleted).map((each) => (
          <option key={each.key} value={each.key}>
            {each.name}
          </option>
        ))}
      </Select>
      <TextField
        label={`From (${timeZone} time)`}
        type="datetime-local"
        value={from}
        hint={explain(start, timeZone)}
        error={tried && !start ? 'Enter a date and time.' : undefined}
        onChange={(event) => setFrom(event.target.value)}
        required
      />
      <TextField
        label={`Until (${timeZone} time)`}
        type="datetime-local"
        value={until}
        hint={explain(end, timeZone)}
        error={backwards ? 'Choose a moment after the start.' : tried && !end ? 'Enter a date and time.' : undefined}
        onChange={(event) => setUntil(event.target.value)}
        required
      />
      <div className="pl-actions">
        <Button variant="secondary" onClick={onCancel}>
          Cancel
        </Button>
        <Button type="submit" busy={busy}>
          Save override
        </Button>
      </div>
    </form>
  );
}
