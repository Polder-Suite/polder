import { useState, type FormEvent, type ReactNode } from 'react';
import { AccessDialog } from './AccessDialog';
import { api } from './api';
import { Button } from './components/Button';
import { Dialog } from './components/Dialog';
import { Avatar, StatusTag } from './components/display';
import { TextField } from './components/fields';
import { EmptyState, ErrorState, Loaded, PageHeader } from './components/states';
import { KEY_PATTERN, suggestKey, usePeople, type Person } from './people';
import { useSession } from './session';

/** The people of a product. Who can sign in comes from Hub. */
export function PeoplePage() {
  const { can } = useSession();
  return (
    <PeopleList
      columns={[{ title: 'Access', render: (person) => <AccessTag person={person} /> }]}
      manage={(person) => (person.sign_in === 'active' ? 'Change access' : 'Give access')}
      dialog={(person, dialog) => <AccessDialog person={person} {...dialog} />}
      add={can('accounts:write') ? { label: 'Give access', dialog: (dialog) => <AccessDialog {...dialog} /> } : undefined}
    >
      Everyone in your organisation, also people who never sign in. For example someone who is only on a schedule.
    </PeopleList>
  );
}

function AccessTag({ person }: { person: Person }) {
  if (person.sign_in !== 'active') return <StatusTag>No access</StatusTag>;
  if (person.linked) return <StatusTag tone="success">Has access</StatusTag>;
  return <StatusTag tone="warning">Not in Polder Hub yet</StatusTag>;
}

interface DialogActions {
  onClose: () => void;
  onChanged: () => void;
}

/** A table to add and edit people, for a product and for Hub. */
export function PeopleList({
  children,
  columns,
  manage,
  dialog,
  add,
}: {
  children: ReactNode;
  columns: { title: string; render: (person: Person) => ReactNode }[];
  /** The name of the button for who manages accounts. */
  manage: (person: Person) => string | null;
  dialog: (person: Person, actions: DialogActions) => ReactNode;
  /** One more way to add people. */
  add?: { label: string; dialog: (actions: DialogActions) => ReactNode };
}) {
  const people = usePeople();
  const { can } = useSession();
  const canWrite = can('people:write');
  const canManage = can('accounts:write');
  // `null` is closed and `'new'` adds someone.
  const [editing, setEditing] = useState<Person | 'new' | null>(null);
  const [managing, setManaging] = useState<string | null>(null);
  const [adding, setAdding] = useState(false);
  // The newest version, so that the dialog follows what changed.
  const managed = people.data?.find((person) => person.key === managing);
  const onChanged = () => void people.refetch();
  const actions = (canWrite || add) && (
    <>
      {canWrite && (
        <Button icon="plus" variant={add ? 'secondary' : 'primary'} onClick={() => setEditing('new')}>
          Add person
        </Button>
      )}
      {add && <Button onClick={() => setAdding(true)}>{add.label}</Button>}
    </>
  );

  return (
    <>
      <PageHeader title="People" actions={actions}>
        {children}
      </PageHeader>
      <Loaded data={people}>
        {(items) =>
          items.length === 0 ? (
            <EmptyState title="There are no people yet" action={actions} />
          ) : (
            <div className="pl-scroll">
              <table className="pl-table">
                <thead>
                  <tr>
                    <th scope="col">Name</th>
                    <th scope="col">Key</th>
                    <th scope="col">Email</th>
                    {columns.map(({ title }) => (
                      <th scope="col" key={title}>
                        {title}
                      </th>
                    ))}
                    {(canWrite || canManage) && (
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
                      {columns.map(({ title, render }) => (
                        <td key={title}>{render(person)}</td>
                      ))}
                      {(canWrite || canManage) && (
                        <td>
                          <div className="pl-table__actions">
                            {canWrite && (
                              <Button variant="quiet" onClick={() => setEditing(person)}>
                                Edit<span className="pl-hidden"> {person.name}</span>
                              </Button>
                            )}
                            {canManage && manage(person) && (
                              <Button variant="quiet" onClick={() => setManaging(person.key)}>
                                {manage(person)}
                                <span className="pl-hidden"> {person.name}</span>
                              </Button>
                            )}
                          </div>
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
              onChanged();
            }}
          />
        )}
      </Dialog>
      {managed && dialog(managed, { onClose: () => setManaging(null), onChanged })}
      {adding && add?.dialog({ onClose: () => setAdding(false), onChanged })}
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
