import { useState, type FormEvent } from 'react';
import { api } from './api';
import { Button } from './components/Button';
import { Dialog } from './components/Dialog';
import { Avatar } from './components/display';
import { TextField } from './components/fields';
import { Loaded, EmptyState, ErrorState, PageHeader } from './components/states';
import { KEY_PATTERN, suggestKey, usePeople, type Person } from './people';
import { useSession } from './session';

export function PeoplePage() {
  const people = usePeople();
  const canWrite = useSession().can('people:write');
  // `null` is closed and `'new'` adds someone.
  const [editing, setEditing] = useState<Person | 'new' | null>(null);
  const add = canWrite && (
    <Button icon="plus" onClick={() => setEditing('new')}>
      Add person
    </Button>
  );

  return (
    <>
      <PageHeader title="People" actions={add}>
        Everyone in your workspace.
      </PageHeader>
      <Loaded data={people}>
        {(items) =>
          items.length === 0 ? (
            <EmptyState title="There are no people yet" action={add} />
          ) : (
            <div className="pl-scroll">
              <table className="pl-table">
                <thead>
                  <tr>
                    <th scope="col">Name</th>
                    <th scope="col">Key</th>
                    <th scope="col">Email</th>
                    {canWrite && (
                      <th scope="col">
                        <span className="pl-hidden">Actions</span>
                      </th>
                    )}
                  </tr>
                </thead>
                <tbody>
                  {items.map((person) => (
                    <tr key={person.key}>
                      <th scope="row">
                        <span className="pl-person">
                          <Avatar name={person.name} decorative />
                          {person.name}
                        </span>
                      </th>
                      <td className="pl-key">{person.key}</td>
                      <td>{person.email ?? <span className="pl-muted">None</span>}</td>
                      {canWrite && (
                        <td>
                          <Button variant="quiet" onClick={() => setEditing(person)}>
                            Edit<span className="pl-hidden"> {person.name}</span>
                          </Button>
                        </td>
                      )}
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )
        }
      </Loaded>
      <Dialog
        open={editing !== null}
        title={editing === 'new' ? 'Add person' : 'Edit person'}
        onClose={() => setEditing(null)}
      >
        {editing !== null && (
          <PersonForm
            person={editing === 'new' ? undefined : editing}
            people={people.data ?? []}
            onCancel={() => setEditing(null)}
            onSaved={() => {
              setEditing(null);
              void people.refetch();
            }}
          />
        )}
      </Dialog>
    </>
  );
}

function PersonForm({
  person,
  people,
  onCancel,
  onSaved,
}: {
  /** Leave out to add someone. */
  person?: Person;
  people: Person[];
  onCancel: () => void;
  onSaved: () => void;
}) {
  const [name, setName] = useState(person?.name ?? '');
  const [typedKey, setKey] = useState<string>();
  const [email, setEmail] = useState(person?.email ?? '');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  const key = person?.key ?? typedKey ?? suggestKey(name);
  // Saving under a key that exists would replace that person.
  const taken = !person && people.some((other) => other.key === key);

  async function save(event: FormEvent) {
    event.preventDefault();
    if (taken) return;
    setBusy(true);
    setError(undefined);
    try {
      await api.put(`/v1/people/${encodeURIComponent(key)}`, { name: name.trim(), email: email.trim() || null });
      onSaved();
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
        hint={person ? 'A key cannot be changed.' : 'Lowercase letters, digits, hyphens and underscores.'}
        error={taken ? 'Someone already has this key. Choose another one.' : undefined}
        value={key}
        onChange={(event) => setKey(event.target.value)}
        readOnly={Boolean(person)}
        pattern={KEY_PATTERN}
        required
      />
      <TextField label="Email (optional)" type="email" value={email} onChange={(event) => setEmail(event.target.value)} />
      <div className="pl-actions">
        <Button variant="secondary" onClick={onCancel}>
          Cancel
        </Button>
        <Button type="submit" busy={busy}>
          Save
        </Button>
      </div>
    </form>
  );
}
