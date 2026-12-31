/** The dialogs of the item page: edit the item, edit relations, record a change and delete. */
import { useRef, useState, type FormEvent } from 'react';
import {
  api,
  ApiError,
  Banner,
  Button,
  ErrorState,
  KEY_PATTERN,
  Loaded,
  newIdempotencyKey,
  Select,
  TextArea,
  TextField,
  useWorkspaceValue,
  WorkspaceField,
} from '@polder/ui';
import {
  applyTicks,
  itemPath,
  KINDS,
  LIFECYCLES,
  RELATIONS,
  useAllItems,
  type ItemDetail,
  type Properties,
  type RelationType,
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

const SUGGESTED = ['environment', 'region', 'criticality', 'url'];

interface Added {
  id: number;
  name: string;
  value: string;
}

/** Only what the person did to the properties, so that the rest follows what is saved. */
export function useProperties() {
  /** A new value by name, or `null` to remove it. */
  const [changed, setChanged] = useState<Record<string, string | null>>({});
  const [added, setAdded] = useState<Added[]>([]);
  return { changed, setChanged, added, setAdded };
}
type Edits = ReturnType<typeof useProperties>;

/** What is saved with the edits on top. A value that was not changed keeps its type. */
export function buildProperties(saved: Properties, { changed, added }: Edits): Properties {
  const result = { ...saved };
  for (const [name, value] of Object.entries(changed)) {
    if (value === null || !value.trim()) delete result[name];
    else result[name] = value === String(saved[name]) ? saved[name]! : value.trim();
  }
  for (const row of added) {
    if (row.name && row.value.trim()) result[row.name] = row.value.trim();
  }
  return result;
}

const sameProperties = (a: Properties, b: Properties) =>
  Object.keys(a).length === Object.keys(b).length && Object.entries(a).every(([name, value]) => b[name] === value);

export function PropertyFields({ saved, properties }: { saved: Properties; properties: Edits }) {
  const { changed, setChanged, added, setAdded } = properties;
  const next = useRef(0);
  const names = [...new Set([...Object.keys(saved), ...Object.keys(changed)])].filter(
    (name) => changed[name] !== null,
  );
  const edit = (id: number, more: Partial<Added>) =>
    setAdded((old) => old.map((row) => (row.id === id ? { ...row, ...more } : row)));
  return (
    <fieldset className="cat-picker">
      <legend>Properties</legend>
      {names.map((name) => (
        <div className="cat-property" key={name}>
          <TextField
            label={name}
            value={changed[name] ?? String(saved[name] ?? '')}
            onChange={(event) => setChanged((old) => ({ ...old, [name]: event.target.value }))}
          />
          <Button variant="quiet" onClick={() => setChanged((old) => ({ ...old, [name]: null }))}>
            Remove<span className="pl-hidden"> {name}</span>
          </Button>
        </div>
      ))}
      {added.map((row) => (
        <div className="cat-property" key={row.id}>
          <TextField
            label="Property name"
            list="cat-property-names"
            pattern={KEY_PATTERN}
            title="Lowercase letters, digits, hyphens and underscores"
            value={row.name}
            onChange={(event) => edit(row.id, { name: event.target.value })}
            required
          />
          <TextField
            label="Value"
            value={row.value}
            onChange={(event) => edit(row.id, { value: event.target.value })}
            required
          />
          <Button variant="quiet" onClick={() => setAdded((old) => old.filter((other) => other.id !== row.id))}>
            Remove<span className="pl-hidden"> this property</span>
          </Button>
        </div>
      ))}
      <datalist id="cat-property-names">
        {SUGGESTED.map((name) => (
          <option key={name} value={name} />
        ))}
      </datalist>
      <div>
        <Button
          variant="secondary"
          icon="plus"
          onClick={() => setAdded((old) => [...old, { id: next.current++, name: '', value: '' }])}
        >
          Add property
        </Button>
      </div>
    </fieldset>
  );
}

const FIELDS = ['name', 'description', 'owner', 'kind'] as const;
type Field = (typeof FIELDS)[number];

/**
 * `PUT` stores what people set, and a field that is left out follows the sources.
 * So the form holds what was set by hand, and shows what a source says as a hint.
 */
export function EditItemForm({
  item,
  etag,
  teams,
  teamName,
  onReload,
  onCancel,
  onSaved,
}: {
  item: ItemDetail;
  etag: string | null;
  teams: Team[];
  teamName: (key: string) => string;
  onReload: () => Promise<void>;
  onCancel: () => void;
  onSaved: () => void;
}) {
  // Only what the person changed. The rest follows `item`, also after a reload.
  const [typed, setTyped] = useState<Partial<Record<Field | 'lifecycle', string>>>({});
  const properties = useProperties();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  const [conflict, setConflict] = useState(false);
  const where = useWorkspaceValue(item.workspace);
  const set = item.set_by_hand;
  const value = (field: Field) => typed[field] ?? set[field] ?? '';
  const change = (field: Field | 'lifecycle') => (event: { target: { value: string } }) =>
    setTyped((old) => ({ ...old, [field]: event.target.value }));
  const fromSource = item.sources.length > 0;
  const fromSources = Object.entries(item.properties).filter(([name]) => !(name in set.properties));

  function hint(field: 'name' | 'description') {
    if (set[field] !== null) {
      return fromSource
        ? 'Set by hand. Empty this field to follow the sources again.'
        : 'Set by hand.';
    }
    const current = item[field];
    if (field === 'name' && current === item.key) return 'Leave empty to use the key as the name.';
    if (current === null) return 'Leave empty to let a source fill this in.';
    return `Leave empty to follow the sources. They say: ${current}`;
  }

  /** Under a drop-down whose first option leaves it to the sources. */
  const chosenHint = (field: 'owner' | 'kind') =>
    set[field] === null
      ? 'Not set by hand.'
      : fromSource
        ? 'Set by hand. Choose the first option to follow the sources again.'
        : 'Set by hand.';

  async function save(event: FormEvent) {
    event.preventDefault();
    const lifecycle = typed.lifecycle ?? set.lifecycle;
    const nextProperties = buildProperties(set.properties, properties);
    const body: Partial<Record<Field | 'workspace', string>> & { lifecycle: string; properties: Properties } = {
      lifecycle,
      properties: nextProperties,
      // Left out keeps it where it is.
      ...where.body,
    };
    let changed =
      body.workspace !== undefined ||
      lifecycle !== set.lifecycle ||
      !sameProperties(set.properties, nextProperties);
    for (const field of FIELDS) {
      const next = typed[field];
      const before: SetByHand[Field] = set[field];
      if (next === undefined || next === (before ?? '')) {
        if (before !== null) body[field] = before;
      } else {
        changed = true;
        if (next.trim()) body[field] = next.trim();
      }
    }
    // Saving nothing would still mark the item as kept by hand.
    if (!changed) return onCancel();
    setBusy(true);
    setError(undefined);
    setConflict(false);
    try {
      await api.put(itemPath(item.key), body, { ifMatch: etag ?? undefined });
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
  const sourceOwner = set.owner === null ? item.owner : null;
  const unset = fromSource
    ? `Follow the sources${set.kind === null ? `: ${KINDS[item.kind]}` : ''}`
    : 'Not set: Service';
  return (
    <form className="pl-stack" onSubmit={save}>
      {conflict && (
        <Banner tone="warning" title="Someone else changed this item while you were editing.">
          Nothing was saved. The fields you did not change now show their values, and your changes are still here.
          Check them and save again.
        </Banner>
      )}
      {error !== undefined && <ErrorState error={error} />}
      {item.missing && (
        <p className="pl-muted">
          No source sees this item any more. If you save, it counts as kept by hand and is no longer marked as
          missing.
        </p>
      )}
      <TextField label="Name" value={value('name')} onChange={change('name')} hint={hint('name')} />
      <WorkspaceField value={where.value} onChange={where.setValue} current={item.workspace} />
      <TextArea
        label="Description"
        value={value('description')}
        onChange={change('description')}
        hint={hint('description')}
      />
      <Select label="Kind" value={value('kind')} onChange={change('kind')} hint={chosenHint('kind')}>
        <option value="">{unset}</option>
        {Object.entries(KINDS).map(([key, label]) => (
          <option key={key} value={key}>
            {label}
          </option>
        ))}
      </Select>
      <Select
        label="Lifecycle"
        value={typed.lifecycle ?? set.lifecycle}
        onChange={change('lifecycle')}
        hint="Only people set this. Retired items are left out of impact."
      >
        {Object.entries(LIFECYCLES).map(([key, label]) => (
          <option key={key} value={key}>
            {label}
          </option>
        ))}
      </Select>
      <Select label="Owner team" value={owner} onChange={change('owner')} hint={chosenHint('owner')}>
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
      <PropertyFields saved={set.properties} properties={properties} />
      {fromSources.length > 0 && (
        <p className="pl-muted cat-wrap">
          From the sources: {fromSources.map(([name, found]) => `${name}: ${found}`).join(', ')}. Add a property with
          the same name to set your own.
        </p>
      )}
      <Actions busy={busy} label="Save" onCancel={onCancel} />
    </form>
  );
}

/** A type of relation and the other item, as one text. Keys hold no spaces. */
const pair = (type: RelationType, item: string) => `${type} ${item}`;
const declared = (item: ItemDetail) =>
  item.relations.filter((r) => r.known_from === 'declared').map((r) => pair(r.type, r.item));

export function RelationsForm({
  item,
  onCancel,
  onSaved,
}: {
  item: ItemDetail;
  onCancel: () => void;
  onSaved: () => void;
}) {
  const items = useAllItems();
  const [type, setType] = useState<RelationType>('runs_on');
  const [ticks, setTicks] = useState(new Map<string, boolean>());
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  const saved = declared(item);
  const ticked = (key: string) => ticks.get(pair(type, key)) ?? saved.includes(pair(type, key));
  const chosen = applyTicks(saved, ticks);

  async function save(event: FormEvent) {
    event.preventDefault();
    if (ticks.size === 0) return onCancel();
    setBusy(true);
    setError(undefined);
    try {
      // This call has no If-Match, so put the ticks on top of what is saved now.
      const now = await api.get<ItemDetail>(itemPath(item.key));
      const relations = applyTicks(declared(now), ticks).map((each) => {
        const [type, item] = each.split(' ');
        return { type, item };
      });
      await api.put(`${itemPath(item.key)}/relations`, { relations });
      onSaved();
    } catch (caught) {
      setError(caught);
      setBusy(false);
    }
  }

  return (
    <Loaded data={items}>
      {(all) => {
        const names = new Map(all.map((other) => [other.key, other.name]));
        // Also what is declared but not in the list, such as a retired item.
        for (const each of saved) {
          const key = each.split(' ')[1]!;
          if (!names.has(key)) names.set(key, key);
        }
        names.delete(item.key);
        // Ticked ones come first, so that you see what is saved.
        const options = [...names]
          .map(([key, label]) => ({ key, label }))
          .sort((a, b) => Number(saved.includes(pair(type, b.key))) - Number(saved.includes(pair(type, a.key))));
        if (options.length === 0) {
          return <p>There are no other items yet. Add one first.</p>;
        }
        return (
          <form className="pl-stack" onSubmit={save}>
            {error !== undefined && <ErrorState error={error} />}
            <Select
              label="Type of relation"
              value={type}
              onChange={(event) => setType(event.target.value as RelationType)}
              hint={type === 'part_of' ? 'If a part breaks, the whole is affected.' : undefined}
            >
              {Object.entries(RELATIONS).map(([key, label]) => {
                const count = chosen.filter((each) => each.startsWith(`${key} `)).length;
                return (
                  <option key={key} value={key}>
                    {count ? `${label.out} (${count})` : label.out}
                  </option>
                );
              })}
            </Select>
            <p className="pl-muted">
              Tick the items for each type that applies to {item.name}. What sources saw stays, also when it is not
              ticked.
            </p>
            <Picker
              key={type}
              legend={RELATIONS[type].out}
              searchLabel="Search items"
              options={options}
              selected={ticked}
              onToggle={(key, on) => setTicks((old) => new Map(old).set(pair(type, key), on))}
            />
            <Actions busy={busy} label="Save" onCancel={onCancel} />
          </form>
        );
      }}
    </Loaded>
  );
}

export function ChangeForm({
  itemKey,
  onCancel,
  onSaved,
}: {
  itemKey: string;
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
      await api.post(`${itemPath(itemKey)}/changes`, body, { idempotencyKey: sent.current.key });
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

export function DeleteForm({
  item,
  etag,
  onCancel,
  onDeleted,
}: {
  item: ItemDetail;
  etag: string | null;
  onCancel: () => void;
  onDeleted: () => void;
}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();

  async function remove(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(undefined);
    try {
      await api.delete(itemPath(item.key), { ifMatch: etag ?? undefined });
      onDeleted();
    } catch (caught) {
      setError(caught);
      setBusy(false);
    }
  }

  return (
    <form className="pl-stack" onSubmit={remove}>
      {error !== undefined && <ErrorState error={error} />}
      <p className="cat-wrap">
        Delete {item.name}? Its relations and changes are deleted with it. This cannot be undone.
      </p>
      <div className="pl-actions">
        <Button variant="secondary" onClick={onCancel}>
          Cancel
        </Button>
        <Button type="submit" variant="danger" busy={busy}>
          Delete item
        </Button>
      </div>
    </form>
  );
}
