import { useState } from 'react';
import { api } from './api';
import { Button } from './components/Button';
import { Dialog } from './components/Dialog';
import { Select } from './components/Select';
import { ErrorState, Loaded } from './components/states';
import { HUB } from './hub';
import type { Person } from './people';
import { ALL, MOST, READ, type Choice } from './permissions';
import { useSession } from './session';
import { useSubmit } from './shell/Gate';
import { useData } from './useData';

/** One item of `GET /v1/hub/people`. */
interface HubPerson {
  subject: string;
  key: string;
  name: string;
  /** Who this is here, when someone said so. */
  person_key: string | null;
  /** Has an account here already. */
  has_access: boolean;
  /** Someone here has the same key, and may be somebody else. */
  same_key: boolean;
  /** Blocked in Polder Hub. */
  blocked?: boolean;
}

/** Gives someone from Hub access, or changes it. */
export function AccessDialog(props: {
  /** Someone who is here already. Leave out to choose from Hub. */
  person?: Person;
  onClose: () => void;
  onChanged: () => void;
}) {
  const { person } = props;
  const people = useData('/v1/hub/people', (signal) => api.all<HubPerson>('/v1/hub/people', { signal }));
  return (
    <Dialog open title={person ? `Access of ${person.name}` : 'Give access'} onClose={props.onClose}>
      <Loaded data={people}>
        {(items) => {
          const known = person && items.find((other) => other.person_key === person.key);
          // Whoever is somebody here already is not in the list.
          const options = known ? [known] : items.filter((other) => (person ? !other.person_key : !other.has_access));
          return options.length === 0 ? (
            <div className="pl-stack">
              <p>Everybody in {HUB} has access already. Invite someone in {HUB} first.</p>
              <div className="pl-actions">
                <Button onClick={props.onClose}>Close</Button>
              </div>
            </div>
          ) : (
            <AccessForm {...props} known={known} options={options} />
          );
        }}
      </Loaded>
    </Dialog>
  );
}

function AccessForm({
  person,
  known,
  options,
  onClose,
  onChanged,
}: {
  person?: Person;
  known?: HubPerson;
  options: HubPerson[];
  onClose: () => void;
  onChanged: () => void;
}) {
  const { permissions: own } = useSession();
  const [subject, setSubject] = useState(known?.subject ?? '');
  const [same, setSame] = useState('');
  const [removing, setRemoving] = useState(false);
  const chosen = options.find((option) => option.subject === subject);

  const choices: Choice[] = [MOST, READ, ALL];
  const [choice, setChoice] = useState(0);

  const asks = !person && chosen?.same_key;
  const { busy, error, onSubmit } = useSubmit(async () => {
    const body = {
      permissions: choices[choice]!.permissions(own),
      ...(person && !known && { same_as: person.key }),
      ...(asks && (same === 'yes' ? { same_as: chosen.key } : { someone_new: true })),
    };
    try {
      await api.put(`/v1/hub/people/${encodeURIComponent(subject)}`, body);
      onClose();
    } finally {
      // Also after a mistake, because someone else may have changed it too.
      onChanged();
    }
  });

  if (person && removing) {
    return <RemoveForm person={person} onBack={() => setRemoving(false)} onClose={onClose} onChanged={onChanged} />;
  }
  const name = person?.name ?? chosen?.name;
  return (
    <form className="pl-stack" onSubmit={onSubmit}>
      {error !== undefined && <ErrorState error={error} />}
      {!known && (
        <Select
          label={person ? `Who is ${person.name} in ${HUB}?` : 'Who?'}
          hint={
            person
              ? 'Choose with care. This person can then sign in here and is this person from now on.'
              : `Everybody in ${HUB} who has no access here. Someone who is not in the list is invited in ${HUB} first.`
          }
          value={subject}
          onChange={(event) => setSubject(event.target.value)}
          options={[
            { value: '', label: 'Choose a person' },
            ...options.map((option) => ({
              value: option.subject,
              label: option.blocked
                ? `${option.name} (${option.key}, blocked in ${HUB})`
                : `${option.name} (${option.key})`,
            })),
          ]}
          required
        />
      )}
      {asks && (
        <Select
          label={`There is a person ${chosen.key} here already. Is that ${chosen.name}?`}
          value={same}
          onChange={(event) => setSame(event.target.value)}
          options={[
            { value: '', label: 'Choose one' },
            { value: 'yes', label: 'Yes, the same person' },
            { value: 'no', label: 'No, somebody else' },
          ]}
          required
        />
      )}
      <Select
        label={name ? `What can ${name} do?` : 'What can they do?'}
        hint="Accounts: giving people access and taking it away."
        value={choice}
        onChange={(event) => setChoice(Number(event.target.value))}
        options={choices.map(({ label }, index) => ({ value: String(index), label }))}
      />
      <div className="pl-actions">
        {person?.sign_in === 'active' && (
          <Button variant="secondary" disabled={busy} onClick={() => setRemoving(true)}>
            Take access away
          </Button>
        )}
        <Button type="submit" busy={busy}>
          {known?.has_access ? 'Save' : 'Give access'}
        </Button>
      </div>
    </form>
  );
}

function RemoveForm(props: { person: Person; onBack: () => void; onClose: () => void; onChanged: () => void }) {
  const { person } = props;
  const { busy, error, onSubmit } = useSubmit(async () => {
    try {
      await api.delete(`/v1/people/${encodeURIComponent(person.key)}/sign-in`);
      props.onClose();
    } finally {
      props.onChanged();
    }
  });
  return (
    <form className="pl-stack" onSubmit={onSubmit}>
      {error !== undefined && <ErrorState error={error} />}
      <p>
        {person.name} is signed out here and cannot sign in here anymore. In {HUB} and in other products nothing changes.
      </p>
      <p>
        Their API tokens stop working too, also those of agents that act for them. Tokens of a service keep working, also
        when {person.name} made them. Check those on the API tokens page.
      </p>
      <p>The person stays in the list.</p>
      <div className="pl-actions">
        <Button variant="secondary" autoFocus onClick={props.onBack}>
          Back
        </Button>
        <Button type="submit" variant="danger" busy={busy}>
          Take access away
        </Button>
      </div>
    </form>
  );
}
