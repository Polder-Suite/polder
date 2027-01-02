/**
 * What is at the old addresses of the People and Sign-in pages of a product: people are
 * managed in Hub. The one thing left to do here is to say who someone from Hub is, when
 * the product knew them already.
 */
import { useState } from 'react';
import { api } from './api';
import { Button, LinkButton } from './components/Button';
import { Select } from './components/Select';
import { ErrorState, Loaded, PageHeader } from './components/states';
import { HUB } from './hub';
import { usePeople, type Person } from './people';
import { useProductUrl } from './products';
import { useSession } from './session';
import { useSubmit } from './shell/Gate';
import { useData } from './useData';
import { useWorkspaces } from './workspaces';

/** One item of `GET /v1/hub/people`. */
interface HubPerson {
  subject: string;
  key: string;
  name: string;
  blocked?: boolean;
  /** Who this is here, when that is known. */
  person_key: string | null;
  /** Someone here has the same key, and may be somebody else. */
  same_key: boolean;
}

export function PeopleElsewhere() {
  const { can } = useSession();
  const hub = useProductUrl('hub');
  const { carry } = useWorkspaces();
  return (
    <>
      <PageHeader title="People" column>
        People are managed in {HUB}: who is in the organisation, what role they have and which workspaces they are in.
      </PageHeader>
      {hub && can('accounts:write') && (
        <div>
          <LinkButton href={carry(`${hub}/people`)}>Open People in {HUB}</LinkButton>
        </div>
      )}
      {!can('accounts:write') && <p>Ask an admin of your organisation to change something.</p>}
      {can('accounts:write') && <Connect />}
    </>
  );
}

/** Only there when someone from Hub could be a person who is here already. */
function Connect() {
  const found = useData('/v1/hub/people', (signal) => api.all<HubPerson>('/v1/hub/people', { signal }));
  const people = usePeople();
  const [done, setDone] = useState('');
  const theirs = (found.data ?? []).filter((person) => person.person_key === null);
  const here = (people.data ?? []).filter((person) => !person.linked && !person.deleted);
  const some = theirs.length > 0 && here.length > 0;

  return (
    <>
      <p role="status">{done}</p>
      {found.data === undefined && found.error !== undefined && (
        <ErrorState error={found.error} onRetry={() => void found.refetch()} />
      )}
      {some && (
        <Loaded data={people}>
          {() => (
            <ConnectForm
              // Starts over after each one.
              key={theirs.length}
              theirs={theirs}
              here={here}
              onConnected={(name) => {
                setDone(`${name} is connected.`);
                void found.refetch();
                void people.refetch();
              }}
            />
          )}
        </Loaded>
      )}
    </>
  );
}

function ConnectForm({
  theirs,
  here,
  onConnected,
}: {
  theirs: HubPerson[];
  here: Person[];
  onConnected: (name: string) => void;
}) {
  const [subject, setSubject] = useState('');
  const [typed, setTyped] = useState<string>();
  const chosen = theirs.find((person) => person.subject === subject);
  // The same key is a good guess, and still only a guess.
  const key = typed ?? (chosen?.same_key && here.some((person) => person.key === chosen.key) ? chosen.key : '');
  const { busy, error, onSubmit } = useSubmit(async () => {
    await api.put(`/v1/hub/people/${encodeURIComponent(subject)}`, { same_as: key });
    setSubject('');
    setTyped(undefined);
    onConnected(chosen?.name ?? 'This person');
  });
  return (
    <section className="pl-panel pl-stack pl-narrow" aria-labelledby="connect">
      <div>
        <h2 id="connect" className="heading">
          Someone who was here already
        </h2>
        <p className="pl-muted">
          Someone from {HUB} who has not signed in here yet can be a person who is here, such as someone on a schedule.
          Connect them before their first sign-in, so that they do not get in twice.
        </p>
      </div>
      {error !== undefined && <ErrorState error={error} />}
      <form className="pl-stack" onSubmit={onSubmit}>
        <Select
          label={`Who in ${HUB}?`}
          placeholder="Choose a person"
          value={subject}
          onChange={(event) => {
            setSubject(event.target.value);
            setTyped(undefined);
          }}
          options={theirs.map((person) => ({
            value: person.subject,
            label: `${person.name} (${person.key}${person.blocked ? ', blocked' : ''})`,
          }))}
          required
        />
        <Select
          label="Is which person here?"
          hint="Choose with care. They sign in as this person from then on."
          placeholder="Choose a person"
          value={key}
          onChange={(event) => setTyped(event.target.value)}
          options={here.map((person) => ({ value: person.key, label: `${person.name} (${person.key})` }))}
          required
        />
        <div className="pl-actions">
          <Button type="submit" variant="secondary" busy={busy}>
            Connect
          </Button>
        </div>
      </form>
    </section>
  );
}
