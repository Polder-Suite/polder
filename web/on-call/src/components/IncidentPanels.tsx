/** The side column of an incident: people, follow-ups and the postmortem. */
import { useRef, useState, type FormEvent } from 'react';
import {
  api,
  ApiError,
  Avatar,
  Button,
  Checkbox,
  Dialog,
  ErrorState,
  Select,
  TextArea,
  TextField,
} from '@polder/ui';
import { Announce, useAttempt, useNames } from '../common';
import type { FollowUp, IncidentDetail, IncidentRole } from '../model';

const ROLES: { role: IncidentRole; label: string }[] = [
  { role: 'lead', label: 'Lead' },
  { role: 'investigator', label: 'Investigator' },
  { role: 'communication', label: 'Communication' },
];

export function Roles({
  incident,
  path,
  write,
  refetch,
}: {
  incident: IncidentDetail;
  path: string;
  write: boolean;
  refetch: () => Promise<void>;
}) {
  const { people, name } = useNames();
  const [role, setRole] = useState<IncidentRole>();
  const [person, setPerson] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  // The version that was on screen when choosing started.
  const version = useRef<string>(undefined);
  const label = ROLES.find((item) => item.role === role)?.label.toLowerCase();

  async function readVersion() {
    version.current = (await api.getWithETag(path)).etag ?? undefined;
  }

  function change(next: IncidentRole) {
    setRole(next);
    setPerson(incident[next] ?? '');
    setError(undefined);
    version.current = undefined;
    readVersion().catch(setError);
  }

  async function save(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(undefined);
    try {
      await api.put(`${path}/roles/${role}`, { person: person || null }, { ifMatch: version.current });
      await refetch();
      setRole(undefined);
    } catch (caught) {
      setError(caught);
      await refetch();
      // Saving again is then a choice made with the new state on screen.
      if (caught instanceof ApiError && caught.status === 412) await readVersion().catch(() => {});
    }
    setBusy(false);
  }

  return (
    <section className="oc-panel" aria-labelledby="people">
      <h2 id="people">People</h2>
      <ul className="oc-list">
        {ROLES.map(({ role: key, label: title }) => {
          const holder = incident[key];
          return (
            <li key={key} className="oc-who">
              <Avatar name={holder ? name(holder) : '?'} size={32} decorative />
              <span className="oc-grow">
                <strong>{holder ? name(holder) : 'Nobody'}</strong>
                <br />
                <span className="pl-muted">{title}</span>
              </span>
              {write && (
                <Button variant="quiet" onClick={() => change(key)}>
                  Change<span className="pl-hidden"> {title.toLowerCase()}</span>
                </Button>
              )}
            </li>
          );
        })}
      </ul>
      <Dialog open={role !== undefined} title={`Who is ${label}?`} onClose={() => setRole(undefined)}>
        <form className="pl-stack" onSubmit={save}>
          {error !== undefined && <ErrorState error={error} />}
          <p className="pl-muted">
            Now: {role && incident[role] ? name(incident[role]!) : 'nobody'}. Nothing is sent to them.
          </p>
          <Select label="Person" value={person} onChange={(event) => setPerson(event.target.value)}>
            {(role !== 'lead' || !person) && <option value="">Nobody</option>}
            {people
              // Who has the role stays in the list, also after they deleted their account.
              .filter((item) => !item.deleted || item.key === person)
              .map((item) => (
              <option key={item.key} value={item.key}>
                {item.name}
              </option>
            ))}
          </Select>
          <div className="pl-actions">
            <Button variant="secondary" onClick={() => setRole(undefined)}>
              Cancel
            </Button>
            <Button type="submit" busy={busy}>
              Save
            </Button>
          </div>
        </form>
      </Dialog>
    </section>
  );
}

export function FollowUps({
  items,
  path,
  write,
  refetch,
}: {
  items: FollowUp[];
  path: string;
  write: boolean;
  refetch: () => Promise<void>;
}) {
  const [text, setText] = useState('');
  const [busy, setBusy] = useState(false);
  const [ticking, setTicking] = useState<number>();
  const [error, setError] = useState<unknown>();
  const attempt = useAttempt();

  async function add(event: FormEvent) {
    event.preventDefault();
    const body = { text: text.trim() };
    setBusy(true);
    setError(undefined);
    try {
      await api.post(`${path}/follow-ups`, body, { idempotencyKey: attempt.key(body) });
      attempt.done();
      setText('');
      await refetch();
    } catch (caught) {
      attempt.failed(caught);
      setError(caught);
    }
    setBusy(false);
  }

  async function tick(item: FollowUp) {
    setTicking(item.id);
    setError(undefined);
    try {
      await api.post(`${path}/follow-ups/${item.id}/${item.done_at ? 'reopen' : 'done'}`);
    } catch (caught) {
      setError(caught);
    }
    await refetch();
    setTicking(undefined);
  }

  return (
    <section className="oc-panel" aria-labelledby="follow-ups">
      <h2 id="follow-ups">Follow-ups</h2>
      {error !== undefined && <ErrorState error={error} />}
      {items.length === 0 ? (
        <p className="pl-muted">Nothing to fix later yet.</p>
      ) : (
        <ul className="oc-list">
          {items.map((item) => (
            <li key={item.id}>
              <Checkbox
                label={item.text}
                checked={item.done_at !== null}
                // Not disabled while saving, which would move the focus away.
                aria-busy={ticking === item.id || undefined}
                disabled={!write}
                onChange={() => ticking === undefined && void tick(item)}
              />
            </li>
          ))}
        </ul>
      )}
      {write && (
        <form className="oc-filter" onSubmit={add}>
          <TextField
            label="New follow-up"
            value={text}
            onChange={(event) => setText(event.target.value)}
            maxLength={500}
            required
          />
          <Button type="submit" variant="secondary" busy={busy}>
            Add
          </Button>
        </form>
      )}
    </section>
  );
}

export function Postmortem({ path }: { path: string }) {
  const [draft, setDraft] = useState<string>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  const [copied, setCopied] = useState('');
  const field = useRef<HTMLTextAreaElement>(null);

  async function make() {
    setBusy(true);
    setError(undefined);
    setCopied('');
    try {
      setDraft((await api.get<{ markdown: string }>(`${path}/postmortem`)).markdown);
    } catch (caught) {
      setError(caught);
    }
    setBusy(false);
  }

  async function copy() {
    try {
      await navigator.clipboard.writeText(draft!);
      setCopied('Copied.');
    } catch {
      // Without HTTPS a browser gives no clipboard.
      field.current?.select();
      setCopied(document.execCommand?.('copy') ? 'Copied.' : 'Copy the selected text with your keyboard.');
    }
  }

  return (
    <section className="oc-panel" aria-labelledby="postmortem">
      <h2 id="postmortem">Postmortem</h2>
      <p className="pl-muted">A draft in Markdown, made from the timeline. It is not saved here.</p>
      {error !== undefined && <ErrorState error={error} />}
      {draft !== undefined && (
        <div className="oc-draft">
          <TextArea ref={field} label="Postmortem draft" value={draft} readOnly rows={14} />
        </div>
      )}
      <div className="pl-row">
        <Button variant="secondary" onClick={() => void make()} busy={busy}>
          {draft === undefined ? 'Make draft' : 'Make it again'}
        </Button>
        {draft !== undefined && <Button onClick={() => void copy()}>Copy</Button>}
        {copied && <span aria-hidden="true">{copied}</span>}
      </div>
      <Announce>{copied}</Announce>
    </section>
  );
}
