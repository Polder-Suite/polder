/** The dialogs of the service page: edit the service, edit dependencies and record a change. */
import { useRef, useState, type FormEvent } from 'react';
import {
  api,
  ApiError,
  Banner,
  Button,
  ErrorState,
  Loaded,
  newIdempotencyKey,
  Select,
  TextArea,
  TextField,
} from '@polder/ui';
import {
  applyTicks,
  servicePath,
  useAllServices,
  type ServiceDetail,
  type SetByHand,
  type Team,
} from '../data';
import { Picker } from '../parts';

function Actions({ busy, label, onCancel }: { busy: boolean; label: string; onCancel: () => void }) {
  return (
    <div className="pl-actions">
      <Button variant="secondary" onClick={onCancel}>
        Cancel
      </Button>
      <Button type="submit" busy={busy}>
        {label}
      </Button>
    </div>
  );
}

const FIELDS = ['name', 'description', 'owner'] as const;

/**
 * `PUT` stores what people set, and a field that is left out follows the sources.
 * So the form holds what was set by hand, and shows what a source says as a hint.
 */
export function EditServiceForm({
  service,
  etag,
  teams,
  teamName,
  onReload,
  onCancel,
  onSaved,
}: {
  service: ServiceDetail;
  etag: string | null;
  teams: Team[];
  teamName: (key: string) => string;
  onReload: () => Promise<void>;
  onCancel: () => void;
  onSaved: () => void;
}) {
  // Only what the person changed. The rest follows `service`, also after a reload.
  const [typed, setTyped] = useState<Partial<Record<keyof SetByHand, string>>>({});
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  const [conflict, setConflict] = useState(false);
  const set = service.set_by_hand;
  const value = (field: keyof SetByHand) => typed[field] ?? set[field] ?? '';
  const change = (field: keyof SetByHand) => (event: { target: { value: string } }) =>
    setTyped((old) => ({ ...old, [field]: event.target.value }));
  const fromSource = service.sources.length > 0;

  function hint(field: 'name' | 'description') {
    if (set[field] !== null) {
      return fromSource
        ? 'Set by hand. Empty this field to follow the sources again.'
        : 'Set by hand.';
    }
    const current = service[field];
    if (field === 'name' && current === service.key) return 'Leave empty to use the key as the name.';
    if (current === null) return 'Leave empty to let a source fill this in.';
    return `Leave empty to follow the sources. They say: ${current}`;
  }

  async function save(event: FormEvent) {
    event.preventDefault();
    const body: Partial<Record<keyof SetByHand, string>> = {};
    let changed = false;
    for (const field of FIELDS) {
      const next = typed[field];
      if (next === undefined || next === (set[field] ?? '')) {
        if (set[field] !== null) body[field] = set[field];
      } else {
        changed = true;
        if (next.trim()) body[field] = next.trim();
      }
    }
    // Saving nothing would still mark the service as kept by hand.
    if (!changed) return onCancel();
    setBusy(true);
    setError(undefined);
    setConflict(false);
    try {
      await api.put(servicePath(service.key), body, { ifMatch: etag ?? undefined });
      onSaved();
    } catch (caught) {
      if (caught instanceof ApiError && caught.status === 412) {
        await onReload();
        setConflict(true);
      } else {
        setError(caught);
      }
      setBusy(false);
    }
  }

  const owner = value('owner');
  const sourceOwner = set.owner === null ? service.owner : null;
  return (
    <form className="pl-stack" onSubmit={save}>
      {conflict && (
        <Banner tone="warning" title="Someone else changed this service while you were editing.">
          Nothing was saved. The fields you did not change now show their values, and your changes are still here.
          Check them and save again.
        </Banner>
      )}
      {error !== undefined && <ErrorState error={error} />}
      {service.missing && (
        <p className="pl-muted">
          No source sees this service any more. If you save, it counts as kept by hand and is no longer marked as
          missing.
        </p>
      )}
      <TextField label="Name" value={value('name')} onChange={change('name')} hint={hint('name')} />
      <TextArea
        label="Description"
        value={value('description')}
        onChange={change('description')}
        hint={hint('description')}
      />
      <Select
        label="Owner team"
        value={owner}
        onChange={change('owner')}
        hint={
          set.owner === null
            ? 'Not set by hand.'
            : fromSource
              ? 'Set by hand. Choose the first option to follow the sources again.'
              : 'Set by hand.'
        }
      >
        <option value="">
          {sourceOwner ? `Follow the sources: ${teamName(sourceOwner)}` : fromSource ? 'Follow the sources' : 'No owner'}
        </option>
        {teams.map((team) => (
          <option key={team.key} value={team.key}>
            {team.name}
          </option>
        ))}
        {owner && !teams.some((team) => team.key === owner) && <option value={owner}>{owner}</option>}
      </Select>
      <Actions busy={busy} label="Save" onCancel={onCancel} />
    </form>
  );
}

export function DependenciesForm({
  service,
  onCancel,
  onSaved,
}: {
  service: ServiceDetail;
  onCancel: () => void;
  onSaved: () => void;
}) {
  const services = useAllServices();
  const [ticks, setTicks] = useState(new Map<string, boolean>());
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();

  async function save(event: FormEvent) {
    event.preventDefault();
    if (ticks.size === 0) return onCancel();
    setBusy(true);
    setError(undefined);
    try {
      // This call has no If-Match, so put the ticks on top of what is saved now.
      const now = await api.get<ServiceDetail>(servicePath(service.key));
      await api.put(`${servicePath(service.key)}/dependencies`, { depends_on: applyTicks(now.depends_on, ticks) });
      onSaved();
    } catch (caught) {
      setError(caught);
      setBusy(false);
    }
  }

  return (
    <Loaded data={services}>
      {(all) => {
        const others = all.filter((other) => other.key !== service.key);
        // Ticked ones come first, so that you see what is saved.
        const options = [...others]
          .sort((a, b) => Number(service.depends_on.includes(b.key)) - Number(service.depends_on.includes(a.key)))
          .map((other) => ({ key: other.key, label: other.name }));
        if (options.length === 0) {
          return <p>There are no other services yet. Add one first.</p>;
        }
        return (
          <form className="pl-stack" onSubmit={save}>
            {error !== undefined && <ErrorState error={error} />}
            <p className="pl-muted">
              Tick what {service.name} needs to work. Dependencies seen in traffic stay, also when they are not ticked.
            </p>
            <Picker
              legend="Depends on"
              searchLabel="Search services"
              options={options}
              selected={(key) => ticks.get(key) ?? service.depends_on.includes(key)}
              onToggle={(key, on) => setTicks((old) => new Map(old).set(key, on))}
            />
            <Actions busy={busy} label="Save" onCancel={onCancel} />
          </form>
        );
      }}
    </Loaded>
  );
}

export function ChangeForm({
  serviceKey,
  onCancel,
  onSaved,
}: {
  serviceKey: string;
  onCancel: () => void;
  onSaved: () => void;
}) {
  const [title, setTitle] = useState('');
  const [version, setVersion] = useState('');
  const [url, setUrl] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  // The same key for the same content, so that trying again cannot record it twice.
  const sent = useRef<{ body: string; key: string }>(undefined);

  async function save(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(undefined);
    const body = { title: title.trim(), version: version.trim() || undefined, url: url.trim() || undefined };
    const text = JSON.stringify(body);
    if (sent.current?.body !== text) sent.current = { body: text, key: newIdempotencyKey() };
    try {
      await api.post(`${servicePath(serviceKey)}/changes`, body, { idempotencyKey: sent.current.key });
      onSaved();
    } catch (caught) {
      // A refusal is remembered under its key. The next try must run again.
      if (caught instanceof ApiError && caught.status >= 400 && caught.status < 500) sent.current = undefined;
      setError(caught);
      setBusy(false);
    }
  }

  return (
    <form className="pl-stack" onSubmit={save}>
      {error !== undefined && <ErrorState error={error} />}
      <TextField label="What changed" value={title} onChange={(event) => setTitle(event.target.value)} required />
      <TextField label="Version (optional)" value={version} onChange={(event) => setVersion(event.target.value)} />
      <TextField
        label="Link (optional)"
        type="url"
        hint="For example the release or pull request."
        value={url}
        onChange={(event) => setUrl(event.target.value)}
      />
      <Actions busy={busy} label="Record change" onCancel={onCancel} />
    </form>
  );
}
