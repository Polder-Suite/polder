import { useState, type FormEvent } from 'react';
import {
  api,
  ApiError,
  Banner,
  Button,
  ErrorState,
  KEY_PATTERN,
  Select,
  suggestKey,
  TextField,
  viewerTimeZone,
    useWorkspaces,
} from '@polder/ui';
import { useMembers, useNames } from '../common';
import type { Rotation } from '../model';
import { toLocal } from '../zone';

export function RotationForm({
  id,
  rotation,
  etag,
  taken = [],
  onSaved,
  onCancel,
  onReload,
}: {
  /** Leave out to make a new schedule. */
  id?: string;
  rotation?: Rotation;
  etag?: string | null;
  /** Keys that a new schedule cannot use. */
  taken?: string[];
  onSaved: (id: string) => void;
  onCancel: () => void;
  /** Shown when someone else saved in the meantime. */
  onReload?: () => Promise<void>;
}) {
  const { name: nameOf } = useNames();
  const [name, setName] = useState(rotation?.name ?? '');
  const [typedKey, setKey] = useState<string>();
  const [timeZone, setTimeZone] = useState(rotation?.time_zone ?? viewerTimeZone());
  const [startsOn, setStartsOn] = useState(rotation?.starts_on ?? toLocal(new Date(), viewerTimeZone()).slice(0, 10));
  const [handoff, setHandoff] = useState(rotation?.handoff_time.slice(0, 5) ?? '09:00');
  const [days, setDays] = useState(String(rotation?.shift_days ?? 7));
  const [order, setOrder] = useState(rotation?.people ?? []);
  const [moved, setMoved] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  const [missing, setMissing] = useState(false);
  const key = id ?? typedKey ?? suggestKey(name);
  const clash = !id && taken.includes(key);
  const stale = error instanceof ApiError && error.status === 412;
  const { current } = useWorkspaces();
  const people = useMembers((rotation as { workspace?: string } | undefined)?.workspace ?? current);
  const zones = [...new Set([timeZone, 'UTC', ...Intl.supportedValuesOf('timeZone')])].sort();

  function move(from: number, to: number) {
    const next = [...order];
    const [person] = next.splice(from, 1);
    next.splice(to, 0, person!);
    setOrder(next);
    setMoved(`${nameOf(person!)} is now number ${to + 1}.`);
  }

  async function save(event: FormEvent) {
    event.preventDefault();
    setMissing(order.length === 0);
    if (order.length === 0 || clash) return;
    setBusy(true);
    setError(undefined);
    const body: Rotation = {
      name: name.trim(),
      time_zone: timeZone,
      starts_on: startsOn,
      handoff_time: `${handoff}:00`,
      shift_days: Number(days),
      people: order,
      // A new one is made here. What exists stays where it is.
      ...(!id && current !== null ? { workspace: current } : {}),
    };
    try {
      await api.put(`/v1/schedules/${encodeURIComponent(key)}`, body, { ifMatch: etag ?? undefined });
      onSaved(key);
    } catch (caught) {
      setError(caught);
      setBusy(false);
    }
  }

  return (
    <form className="pl-stack" onSubmit={save}>
      {stale ? (
        <Banner
          tone="danger"
          title="Someone else changed this schedule."
          action={
            onReload && (
              <Button variant="secondary" onClick={() => void onReload().catch(setError)}>
                Load their version
              </Button>
            )
          }
        >
          Your changes are not saved. Load their version, then make your changes again.
        </Banner>
      ) : (
        error !== undefined && <ErrorState error={error} />
      )}
      <TextField label="Name" value={name} onChange={(event) => setName(event.target.value)} required />
      {!id && (
        <TextField
          label="Key"
          hint="Lowercase letters, digits, hyphens and underscores. It cannot be changed later."
          error={clash ? 'A schedule already has this key. Choose another one.' : undefined}
          value={key}
          onChange={(event) => setKey(event.target.value)}
          pattern={KEY_PATTERN}
          required
        />
      )}
      <Select
        label="Time zone"
        value={timeZone}
        onChange={(event) => setTimeZone(event.target.value)}
        options={zones.map((zone) => ({ value: zone, label: zone }))}
      />
      <TextField
        label="Start date"
        hint="The first shift starts on this day."
        type="date"
        value={startsOn}
        onChange={(event) => setStartsOn(event.target.value)}
        required
      />
      <TextField
        label="Handoff time"
        hint="When the next person takes over, in the time zone above."
        type="time"
        value={handoff}
        onChange={(event) => setHandoff(event.target.value)}
        required
      />
      <TextField
        label="Shift length in days"
        type="number"
        min={1}
        max={365}
        value={days}
        onChange={(event) => setDays(event.target.value)}
        required
      />
      <fieldset className="oc-fieldset">
        <legend>People, in the order of their turns</legend>
        {order.length > 0 && (
          <ol className="oc-order">
            {order.map((person, index) => (
              <li key={`${person} ${index}`}>
                <span>
                  {index + 1}. {nameOf(person)}
                </span>
                <Button variant="quiet" disabled={index === 0} onClick={() => move(index, index - 1)}>
                  Move up<span className="pl-hidden"> {nameOf(person)}</span>
                </Button>
                <Button variant="quiet" disabled={index === order.length - 1} onClick={() => move(index, index + 1)}>
                  Move down<span className="pl-hidden"> {nameOf(person)}</span>
                </Button>
                <Button variant="quiet" onClick={() => setOrder(order.filter((_, other) => other !== index))}>
                  Remove<span className="pl-hidden"> {nameOf(person)}</span>
                </Button>
              </li>
            ))}
          </ol>
        )}
        <Select
          label="Add a person"
          value=""
          error={missing && order.length === 0 ? 'Add at least one person.' : undefined}
          onChange={(event) => event.target.value && setOrder([...order, event.target.value])}
        >
          <option value="">Choose a person</option>
          {people.map((person) => (
            <option key={person.key} value={person.key}>
              {person.name}
              {order.includes(person.key) ? ' (already in the list)' : ''}
            </option>
          ))}
        </Select>
        <p className="pl-hidden" role="status">
          {moved}
        </p>
      </fieldset>
      <div className="pl-actions">
        <Button variant="secondary" onClick={onCancel}>
          Cancel
        </Button>
        <Button type="submit" busy={busy}>
          Save schedule
        </Button>
      </div>
    </form>
  );
}
