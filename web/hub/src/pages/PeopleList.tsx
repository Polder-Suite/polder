/** The list of people in Hub, and the form to add or edit one. */
import { useState, type FormEvent, type ReactNode } from 'react';
import {
  api,
  Avatar,
  Button,
  Dialog,
  EmptyState,
  ErrorState,
  KEY_PATTERN,
  Loaded,
  PageHeader,
  suggestKey,
  TextField,
  usePeople,
  useSession,
  type Person,
  Row,
  Rows,
} from '@polder/ui';

interface DialogActions {
  onClose: () => void;
  onChanged: () => void;
}

/** The next step for someone who cannot sign in yet. */
export const INVITE = 'Invite';

/** A list to add and edit people. */
export function PeopleList({
  children,
  side,
  manage,
  dialog,
}: {
  children: ReactNode;
  /** At the end of the row, such as their role. */
  side: (person: Person) => ReactNode;
  /** The name of the action for who manages accounts. `INVITE` is a button in the row. */
  manage: (person: Person) => string | null;
  dialog: (person: Person, actions: DialogActions) => ReactNode;
}) {
  const people = usePeople();
  const { can } = useSession();
  const canWrite = can('people:write');
  const canManage = can('accounts:write');
  // `null` is closed and `'new'` adds someone.
  const [editing, setEditing] = useState<Person | 'new' | null>(null);
  const [managing, setManaging] = useState<string | null>(null);
  // The newest version, so that the dialog follows what changed.
  const managed = people.data?.find((person) => person.key === managing);
  const onChanged = () => void people.refetch();
  const actions = canWrite && (
    <Button icon="plus" onClick={() => setEditing('new')}>
      Add person
    </Button>
  );

  return (
    <>
      <PageHeader title="People" actions={actions} column>
        {children}
      </PageHeader>
      <Loaded data={people}>
        {(items) =>
          items.length === 0 ? (
            <EmptyState title="There are no people yet" action={actions} />
          ) : (
            <Rows label="People">
              {items.map((person) => {
                const managing = !person.deleted && canManage ? manage(person) : null;
                return (
                  <Row
                    key={person.key}
                    lead={<Avatar name={person.name} size={36} decorative />}
                    title={person.name}
                    about={
                      <>
                        <span className="pl-key">{person.key}</span>
                        {person.email && ` · ${person.email}`}
                      </>
                    }
                    side={
                      <>
                        {side(person)}
                        {managing === INVITE && (
                          <Button variant="secondary" onClick={() => setManaging(person.key)}>
                            {INVITE}
                            <span className="pl-hidden"> {person.name}</span>
                          </Button>
                        )}
                      </>
                    }
                    menu={{
                      of: person.name,
                      // There is nothing to change about someone who deleted their account.
                      actions: person.deleted
                        ? []
                        : [
                            ...(canWrite ? [{ label: 'Edit', onSelect: () => setEditing(person) }] : []),
                            ...(managing && managing !== INVITE
                              ? [{ label: managing, onSelect: () => setManaging(person.key) }]
                              : []),
                          ],
                    }}
                  />
                );
              })}
            </Rows>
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
