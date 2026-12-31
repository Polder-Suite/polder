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
  suggestKey,
  TextArea,
  TextField,
  useSearch,
  withBase,
  useSession,
} from '@polder/ui';
import { serviceHref, servicePath, usePaged, useTeams, type Service, type Team } from '../data';
import { LoadMore, MissingTag } from '../parts';

type View = 'list' | 'tiles';
const VIEW_KEY = 'catalog.services.view';

/** Changes one filter in the address and keeps the others. */
function setFilter(name: string, value: string) {
  const search = new URLSearchParams(window.location.search);
  if (value) search.set(name, value);
  else search.delete(name);
  const query = search.toString();
  navigate(query ? `/?${query}` : '/', { replace: true });
}

export function ServicesPage() {
  const search = useSearch();
  const q = search.get('q') ?? '';
  const owner = search.get('owner') ?? '';
  const canWrite = useSession().can('services:write');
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
  if (owner) query.set('owner', owner);
  const path = `/v1/services?${query}`;
  const list = usePaged<Service>(path, () => path);
  const filtered = Boolean(q || owner);
  const empty = !filtered && list.first.data?.length === 0;

  function show(next: View) {
    localStorage.setItem(VIEW_KEY, next);
    setView(next);
  }

  const add = canWrite && (
    <Button icon="plus" onClick={() => setAdding(true)}>
      Add service
    </Button>
  );
  const teamOptions = teams.data ?? [];

  return (
    <>
      <PageHeader title="Services" actions={add}>
        What you run, who owns it and what depends on it.
      </PageHeader>
      {!empty && (
        <div className="cat-filters">
          <div className="cat-filters__search">
            <TextField label="Search" type="search" value={text} onChange={(event) => setText(event.target.value)} />
          </div>
          <Select label="Owner team" value={owner} onChange={(event) => setFilter('owner', event.target.value)}>
            <option value="">All teams</option>
            {teamOptions.map((team) => (
              <option key={team.key} value={team.key}>
                {team.name}
              </option>
            ))}
            {owner && !teamOptions.some((team) => team.key === owner) && <option value={owner}>{owner}</option>}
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
          empty ? (
            <FirstSteps add={add} />
          ) : items.length === 0 ? (
            <EmptyState
              title="No services match"
              action={
                <Button variant="secondary" onClick={() => navigate('/', { replace: true })}>
                  Clear the filters
                </Button>
              }
            >
              Try another word or team.
            </EmptyState>
          ) : (
            <>
              <p className="pl-hidden" role="status">
                {items.length} {items.length === 1 ? 'service' : 'services'} shown
                {list.hasMore ? ', there are more' : ''}.
              </p>
              <ul className={view === 'tiles' ? 'cat-services cat-services--tiles' : 'cat-services'}>
                {items.map((service) => (
                  <li key={service.key}>
                    <Avatar name={service.name} kind="thing" size={36} decorative />
                    <div className="cat-services__main">
                      <Link href={serviceHref(service.key)}>{service.name}</Link>
                      <p className="pl-muted">{service.description ?? 'No description'}</p>
                    </div>
                    <div className="cat-services__side">
                      <span>
                        <span className="pl-muted">Owner: </span>
                        {service.owner ? teamName(service.owner) : 'None'}
                      </span>
                      {service.missing && <MissingTag />}
                    </div>
                  </li>
                ))}
              </ul>
              <LoadMore list={list} />
            </>
          )
        }
      </Loaded>
      <Dialog open={adding} title="Add service" onClose={() => setAdding(false)}>
        <NewServiceForm teams={teamOptions} onCancel={() => setAdding(false)} />
      </Dialog>
    </>
  );
}

function syncExample(workspace: string) {
  // `just` passes its arguments through a shell, so a name with a space needs two sets of quotes.
  const name = /^[\w.-]+$/.test(workspace)
    ? workspace
    : /^[\w .-]+$/.test(workspace)
      ? `"'${workspace}'"`
      : '<workspace name>';
  return `# Prints a token. Run it where the server runs.
just run catalog token ${name} service ci sources:write

curl -X PUT ${window.location.origin}${withBase('/v1/sources/aws/services')} \\
  -H "Authorization: Bearer <token>" \\
  -H "Content-Type: application/json" \\
  -d '{"services":[{"key":"checkout-api","depends_on":["ledger"]},{"key":"ledger"}]}'`;
}

function FirstSteps({ add }: { add: React.ReactNode }) {
  const { workspace, can } = useSession();
  const [copied, setCopied] = useState(false);
  const example = syncExample(workspace.name);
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
          <p>A team owns services.</p>
          {can('teams:write') && (
            <LinkButton href="/teams" variant="secondary">
              Go to teams
            </LinkButton>
          )}
        </li>
        <li>
          <h3>Add a service</h3>
          <p>Give it a name, a description and an owner.</p>
          {add}
        </li>
        <li>
          <h3>Say what it depends on</h3>
          <p>Open a service and choose Edit dependencies. Then you can see what breaks if something breaks.</p>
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

function NewServiceForm({ teams, onCancel }: { teams: Team[]; onCancel: () => void }) {
  const [name, setName] = useState('');
  const [typedKey, setKey] = useState<string>();
  const [description, setDescription] = useState('');
  const [owner, setOwner] = useState('');
  const [busy, setBusy] = useState(false);
  const [taken, setTaken] = useState<string>();
  const [error, setError] = useState<unknown>();
  const key = typedKey ?? suggestKey(name);

  async function save(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(undefined);
    try {
      // Saving under a key that exists would change that service.
      const exists = await api.get(servicePath(key)).then(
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
      await api.put(servicePath(key), {
        name: name.trim() || undefined,
        description: description.trim() || undefined,
        owner: owner || undefined,
      });
      navigate(serviceHref(key));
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
        hint="Lowercase letters, digits, hyphens and underscores. Sources use it to find this service."
        error={taken === key ? 'A service already has this key. Choose another one.' : undefined}
        value={key}
        onChange={(event) => setKey(event.target.value)}
        pattern={KEY_PATTERN}
        required
      />
      <TextArea label="Description (optional)" value={description} onChange={(event) => setDescription(event.target.value)} />
      <Select label="Owner team" value={owner} onChange={(event) => setOwner(event.target.value)}>
        <option value="">No owner</option>
        {teams.map((team) => (
          <option key={team.key} value={team.key}>
            {team.name}
          </option>
        ))}
      </Select>
      <div className="pl-actions">
        <Button variant="secondary" onClick={onCancel}>
          Cancel
        </Button>
        <Button type="submit" busy={busy}>
          Add service
        </Button>
      </div>
    </form>
  );
}
