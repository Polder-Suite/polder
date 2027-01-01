import { useState, type FormEvent } from 'react';
import {
  api,
  Avatar,
  Button,
  Dialog,
  EmptyState,
  ErrorState,
  KEY_PATTERN,
  LinkButton,
  Loaded,
  PageHeader,
  suggestKey,
  TextField,
  useSession,
  type Person,
} from '@polder/ui';
import { applyTicks, usePersonName, useTeams, type Team } from '../data';
import { Picker } from '../parts';

export function TeamsPage() {
  const { teams } = useTeams();
  const { people, personName } = usePersonName();
  const canWrite = useSession().can('teams:write');
  // `null` is closed and `'new'` adds a team.
  const [editing, setEditing] = useState<Team | 'new' | null>(null);
  const add = canWrite && (
    <Button icon="plus" onClick={() => setEditing('new')}>
      Add team
    </Button>
  );
  const allowed = useSession().can('teams:read');

  return (
    <>
      <PageHeader title="Teams" actions={add}>
        Who owns your services and other items.
      </PageHeader>
      {!allowed ? (
        <EmptyState title="You cannot see teams">Ask for the permission to read teams.</EmptyState>
      ) : (
        <Loaded data={teams}>
          {(items) =>
            items.length === 0 ? (
              <EmptyState title="There are no teams yet" action={add}>
                Add a team, then make it the owner of a service.
              </EmptyState>
            ) : (
              <ul className="cat-teams">
                {items.map((team) => (
                  <li key={team.key} className="pl-panel pl-stack">
                    <div className="pl-row">
                      <Avatar name={team.name} kind="thing" size={36} decorative />
                      <div className="cat-wrap">
                        <h2 className="subheading">{team.name}</h2>
                        <span className="pl-key">{team.key}</span>
                      </div>
                    </div>
                    {team.members.length === 0 ? (
                      <p className="pl-muted">No members</p>
                    ) : (
                      <ul className="cat-plain" aria-label={`Members of ${team.name}`}>
                        {team.members.map((key) => (
                          <li key={key} className="pl-row">
                            <Avatar name={personName(key)} size={24} decorative />
                            <span className="cat-wrap">{personName(key)}</span>
                          </li>
                        ))}
                      </ul>
                    )}
                    <div className="pl-row cat-teams__actions">
                      <LinkButton variant="secondary" href={`/items?owner=${encodeURIComponent(team.key)}`}>
                        See items<span className="pl-hidden"> of {team.name}</span>
                      </LinkButton>
                      {canWrite && (
                        <Button variant="quiet" onClick={() => setEditing(team)}>
                          Edit<span className="pl-hidden"> {team.name}</span>
                        </Button>
                      )}
                    </div>
                  </li>
                ))}
              </ul>
            )
          }
        </Loaded>
      )}
      <Dialog
        open={editing !== null}
        title={editing === 'new' ? 'Add team' : 'Edit team'}
        onClose={() => setEditing(null)}
      >
        {editing !== null && (
          <TeamForm
            team={editing === 'new' ? undefined : editing}
            people={people.data ?? []}
            peopleError={people.error}
            onCancel={() => setEditing(null)}
            onSaved={() => {
              setEditing(null);
              void teams.refetch();
            }}
          />
        )}
      </Dialog>
    </>
  );
}

function TeamForm({
  team,
  people,
  peopleError,
  onCancel,
  onSaved,
}: {
  /** Leave out to add a team. */
  team?: Team;
  people: Person[];
  peopleError: unknown;
  onCancel: () => void;
  onSaved: () => void;
}) {
  const [typedName, setName] = useState<string>();
  const [typedKey, setKey] = useState<string>();
  const [ticks, setTicks] = useState(new Map<string, boolean>());
  const [busy, setBusy] = useState(false);
  const [taken, setTaken] = useState<string>();
  const [error, setError] = useState<unknown>();
  const name = typedName ?? team?.name ?? '';
  const key = team?.key ?? typedKey ?? suggestKey(name);
  const members = team?.members ?? [];
  // Members who are not in the list of people stay visible, so that they are not dropped unseen.
  const options = [
    ...people
      .filter((person) => !person.deleted || members.includes(person.key))
      .map((person) => ({ key: person.key, label: person.name })),
    ...members.filter((member) => !people.some((person) => person.key === member)).map((k) => ({ key: k, label: k })),
  ];

  async function save(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(undefined);
    try {
      // `PUT` replaces the whole team and the list gives no version, so start from what is saved now.
      const now = (await api.all<Team>('/v1/teams')).find((other) => other.key === key);
      if (!team && now) {
        setTaken(key);
        setBusy(false);
        return;
      }
      await api.put(`/v1/teams/${encodeURIComponent(key)}`, {
        name: (typedName ?? now?.name ?? name).trim(),
        members: applyTicks(now?.members ?? members, ticks),
      });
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
        hint={team ? 'A key cannot be changed.' : 'Lowercase letters, digits, hyphens and underscores.'}
        error={taken === key ? 'A team already has this key. Choose another one.' : undefined}
        value={key}
        onChange={(event) => setKey(event.target.value)}
        readOnly={Boolean(team)}
        pattern={KEY_PATTERN}
        required
      />
      {peopleError !== undefined && <ErrorState error={peopleError} />}
      {options.length === 0 ? (
        <p className="pl-muted">There are no people yet. Invite them in Polder Hub. They show up here after their first sign-in.</p>
      ) : (
        <Picker
          legend="Members"
          searchLabel="Search people"
          options={options}
          selected={(member) => ticks.get(member) ?? members.includes(member)}
          onToggle={(member, on) => setTicks((old) => new Map(old).set(member, on))}
        />
      )}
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
