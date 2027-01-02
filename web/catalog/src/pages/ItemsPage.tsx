import { useEffect, useState, type FormEvent } from 'react';
import {
  api,
  ApiError,
  Avatar,
  Button,
  Dialog,
  EmptyState,
  ErrorState,
  KEY_PATTERN,
  Link,
  LinkButton,
  Loaded,
  navigate,
  PageHeader,
  Select,
  StatusTag,
  suggestKey,
  TextArea,
  TextField,
  useSearch,
  withBase,
  useSession,
  inWorkspace,
  useWorkspaces,
  ReadOnly,
  Row,
  Rows,
} from '@polder/ui';
import {
  itemHref,
  itemPath,
  KINDS,
  LIFECYCLES,
  usePaged,
  useTeams,
  type Item,
  type Kind,
  type Lifecycle,
  type Team,
} from '../data';
import { LoadMore, MissingTag } from '../parts';
import { buildProperties, PropertyFields, useProperties } from './ItemForms';

type View = 'list' | 'tiles';
const VIEW_KEY = 'catalog.services.view';

/** Changes one filter in the address and keeps the others. */
function setFilter(name: string, value: string) {
  const search = new URLSearchParams(window.location.search);
  if (value) search.set(name, value);
  else search.delete(name);
  const query = search.toString();
  navigate(query ? `/items?${query}` : '/items', { replace: true });
}

export function ItemsPage() {
  const search = useSearch();
  const q = search.get('q') ?? '';
  const owner = search.get('owner') ?? '';
  const kind = search.get('kind') ?? '';
  const lifecycle = search.get('lifecycle') ?? '';
  const { current, many, canMake } = useWorkspaces();
  const canWrite = useSession().can('services:write') && canMake;
  const { teams, teamName } = useTeams();
  const [adding, setAdding] = useState(false);
  const [view, setView] = useState<View>(() => (localStorage.getItem(VIEW_KEY) === 'tiles' ? 'tiles' : 'list'));

  const [text, setText] = useState(q);
  const [seen, setSeen] = useState(q);
  if (q !== seen) {
    // The address changed by itself, for example with the back button.
    setSeen(q);
    if (q !== text.trim()) setText(q);
  }
  useEffect(() => {
    if (text.trim() === q) return;
    const timer = setTimeout(() => setFilter('q', text.trim()), 250);
    return () => clearTimeout(timer);
  }, [text, q]);

  const query = new URLSearchParams({ limit: '50' });
  if (q) query.set('q', q);
  if (kind) query.set('kind', kind);
  if (owner) query.set('owner', owner);
  if (lifecycle) query.set('lifecycle', lifecycle);
  const path = inWorkspace(`/v1/items?${query}`, current);
  const list = usePaged<Item>(path, () => path);
  const filtered = Boolean(q || kind || owner || lifecycle);
  const empty = !filtered && list.first.data?.length === 0;

  function show(next: View) {
    localStorage.setItem(VIEW_KEY, next);
    setView(next);
  }

  const add = canWrite && (
    <Button icon="plus" onClick={() => setAdding(true)}>
      Add item
    </Button>
  );
  const teamOptions = teams.data ?? [];
  const facts = (item: Item) => (
    <>
      <span>{KINDS[item.kind]}</span>
      <span>
        <span className="pl-muted">Owner: </span>
        {item.owner ? teamName(item.owner) : 'None'}
      </span>
      {item.lifecycle !== 'live' && <StatusTag>{LIFECYCLES[item.lifecycle]}</StatusTag>}
      {item.missing && <MissingTag />}
    </>
  );

  return (
    <>
      <PageHeader title="Items" actions={add} list={view === 'list'}>
        What you run and use, who owns it and what depends on it.
      </PageHeader>
      <ReadOnly />
      {!empty && (
        <div className="cat-filters">
          <div className="cat-filters__search">
            <TextField label="Search" type="search" value={text} onChange={(event) => setText(event.target.value)} />
          </div>
          <Select label="Kind" value={kind} onChange={(event) => setFilter('kind', event.target.value)}>
            <option value="">All kinds</option>
            {Object.entries(KINDS).map(([value, label]) => (
              <option key={value} value={value}>
                {label}
              </option>
            ))}
          </Select>
          <Select label="Owner team" value={owner} onChange={(event) => setFilter('owner', event.target.value)}>
            <option value="">All teams</option>
            {teamOptions.map((team) => (
              <option key={team.key} value={team.key}>
                {team.name}
              </option>
            ))}
            {owner && !teamOptions.some((team) => team.key === owner) && <option value={owner}>{owner}</option>}
          </Select>
          <Select label="Lifecycle" value={lifecycle} onChange={(event) => setFilter('lifecycle', event.target.value)}>
            <option value="">Planned and live</option>
            {Object.entries(LIFECYCLES).map(([value, label]) => (
              <option key={value} value={value}>
                {label}
              </option>
            ))}
          </Select>
          <div className="cat-toggle" role="group" aria-label="Show as">
            <Button variant="secondary" icon="list" aria-pressed={view === 'list'} onClick={() => show('list')}>
              List
            </Button>
            <Button variant="secondary" icon="apps" aria-pressed={view === 'tiles'} onClick={() => show('tiles')}>
              Tiles
            </Button>
          </div>
        </div>
      )}
      <Loaded data={list.first}>
        {(items) =>
          empty && many ? (
            <EmptyState title="This workspace has no items" action={add}>
              Add one here, or move one that exists to this workspace.
            </EmptyState>
          ) : empty ? (
            <FirstSteps add={add} />
          ) : items.length === 0 ? (
            <EmptyState
              title="No items match"
              action={
                <Button variant="secondary" onClick={() => navigate('/items', { replace: true })}>
                  Clear the filters
                </Button>
              }
            >
              Try another word or filter.
            </EmptyState>
          ) : (
            <>
              <p className="pl-hidden" role="status">
                {items.length} {items.length === 1 ? 'item' : 'items'} shown
                {list.hasMore ? ', there are more' : ''}.
              </p>
              {view === 'tiles' ? (
                <ul className="cat-tiles">
                  {items.map((item) => (
                    <li key={item.key}>
                      <Avatar name={item.name} kind="thing" size={36} decorative />
                      <div className="cat-tiles__main">
                        <Link href={itemHref(item.key)}>{item.name}</Link>
                        <p className="pl-muted">{item.description ?? 'No description'}</p>
                      </div>
                      <div className="pl-row">{facts(item)}</div>
                    </li>
                  ))}
                </ul>
              ) : (
                <Rows label="Items">
                  {items.map((item) => (
                    <Row
                      key={item.key}
                      lead={<Avatar name={item.name} kind="thing" size={36} decorative />}
                      title={item.name}
                      href={itemHref(item.key)}
                      about={item.description ?? 'No description'}
                      side={facts(item)}
                    />
                  ))}
                </Rows>
              )}
              <LoadMore list={list} />
            </>
          )
        }
      </Loaded>
      <Dialog open={adding} title="Add item" onClose={() => setAdding(false)}>
        <NewItemForm kind={kind in KINDS ? (kind as Kind) : 'service'} teams={teamOptions} onCancel={() => setAdding(false)} />
      </Dialog>
    </>
  );
}

function syncExample() {
  return `# Needs a token for a service with sources:write. Make one on the API tokens page
# of Polder Hub, for Catalog.
curl -X PUT ${window.location.origin}${withBase('/v1/sources/aws/items')} \\
  -H "Authorization: Bearer <token>" \\
  -H "Content-Type: application/json" \\
  -d '{"items":[{"key":"checkout-api","relations":[{"type":"runs_on","item":"cluster-1"}]},
       {"key":"cluster-1","kind":"cluster"}]}'`;
}

function FirstSteps({ add }: { add: React.ReactNode }) {
  const { can } = useSession();
  const [copied, setCopied] = useState(false);
  const example = syncExample();
  return (
    <section className="pl-panel pl-stack" aria-labelledby="first-steps">
      <div>
        <h2 id="first-steps" className="heading">
          Your catalog is empty
        </h2>
        <p className="pl-muted">Start by hand, or let a source fill it in.</p>
      </div>
      <ol className="cat-steps">
        <li>
          <h3>Add a team</h3>
          <p>A team owns services, servers, databases and other items.</p>
          {can('teams:write') && (
            <LinkButton href="/teams" variant="secondary">
              Go to teams
            </LinkButton>
          )}
        </li>
        <li>
          <h3>Add an item</h3>
          <p>Give it a name, a kind and an owner.</p>
          {add}
        </li>
        <li>
          <h3>Say how they are related</h3>
          <p>Open an item and choose Edit relations. Then you can see what breaks if something breaks.</p>
        </li>
        <li>
          <h3>Or sync from a source</h3>
          <p>A script or tool can send everything it knows, as often as you like.</p>
          <pre className="cat-code" tabIndex={0} aria-label="Example of a sync">
            <code>{example}</code>
          </pre>
          {navigator.clipboard && (
            <Button
              variant="secondary"
              onClick={() => void navigator.clipboard.writeText(example).then(() => setCopied(true))}
            >
              {copied ? 'Copied' : 'Copy example'}
            </Button>
          )}
        </li>
      </ol>
    </section>
  );
}

function NewItemForm({ kind: first, teams, onCancel }: { kind: Kind; teams: Team[]; onCancel: () => void }) {
  const [name, setName] = useState('');
  const [typedKey, setKey] = useState<string>();
  const [description, setDescription] = useState('');
  const [owner, setOwner] = useState('');
  const [kind, setKind] = useState<string>(first);
  const [lifecycle, setLifecycle] = useState<string>('live');
  const properties = useProperties();
  const { current } = useWorkspaces();
  const [busy, setBusy] = useState(false);
  const [taken, setTaken] = useState<string>();
  const [error, setError] = useState<unknown>();
  const key = typedKey ?? suggestKey(name);

  async function save(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(undefined);
    try {
      // Saving under a key that exists would change that item.
      const exists = await api.get(itemPath(key)).then(
        () => true,
        (caught) => {
          if (caught instanceof ApiError && caught.status === 404) return false;
          throw caught;
        },
      );
      if (exists) {
        setTaken(key);
        setBusy(false);
        return;
      }
      await api.put(itemPath(key), {
        ...(current !== null ? { workspace: current } : {}),
        name: name.trim() || undefined,
        description: description.trim() || undefined,
        owner: owner || undefined,
        kind,
        lifecycle: lifecycle as Lifecycle,
        properties: buildProperties({}, properties),
      });
      navigate(itemHref(key));
    } catch (caught) {
      setError(caught);
      setBusy(false);
    }
  }

  return (
    <form className="pl-stack" onSubmit={save}>
      {error !== undefined && <ErrorState error={error} />}
      <TextField label="Name" value={name} onChange={(event) => setName(event.target.value)} required />
      <TextField
        label="Key"
        hint="Lowercase letters, digits, hyphens and underscores. Sources use it to find this item."
        error={taken === key ? 'An item already has this key. Choose another one.' : undefined}
        value={key}
        onChange={(event) => setKey(event.target.value)}
        pattern={KEY_PATTERN}
        required
      />
      <Select label="Kind" value={kind} onChange={(event) => setKind(event.target.value)}>
        {Object.entries(KINDS).map(([value, label]) => (
          <option key={value} value={value}>
            {label}
          </option>
        ))}
      </Select>
      <Select label="Lifecycle" value={lifecycle} onChange={(event) => setLifecycle(event.target.value)}>
        {Object.entries(LIFECYCLES).map(([value, label]) => (
          <option key={value} value={value}>
            {label}
          </option>
        ))}
      </Select>
      <TextArea label="Description (optional)" value={description} onChange={(event) => setDescription(event.target.value)} />
      <Select label="Owner team" value={owner} onChange={(event) => setOwner(event.target.value)}>
        <option value="">No owner</option>
        {teams.map((team) => (
          <option key={team.key} value={team.key}>
            {team.name}
          </option>
        ))}
      </Select>
      <PropertyFields saved={{}} properties={properties} />
      <div className="pl-actions">
        <Button variant="secondary" onClick={onCancel}>
          Cancel
        </Button>
        <Button type="submit" busy={busy}>
          Add item
        </Button>
      </div>
    </form>
  );
}
