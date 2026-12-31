/** Changes that are waiting for a person to accept or reject them. */
import { useState, type FormEvent } from 'react';
import {
  api,
  Banner,
  Button,
  Dialog,
  EmptyState,
  ErrorState,
  Link,
  Loaded,
  navigate,
  PageHeader,
  Select,
  StatusTag,
  TextArea,
  Time,
  useData,
  useSearch,
  useSession,
} from '@polder/ui';
import {
  actorName,
  capital,
  hasCode,
  pageHref,
  useAttempt,
  useNames,
  usePaged,
  type Space,
  type Suggestion,
} from '../data';
import { diffLines } from '../diff';
import { Actions, DiffView, LoadMore } from '../parts';

const STATES = [
  { value: 'open', label: 'Waiting' },
  { value: 'accepted', label: 'Accepted' },
  { value: 'rejected', label: 'Rejected' },
];

export function SuggestionsPage({ spaces }: { spaces: Space[] }) {
  const allowed = useSession().can('pages:read');
  const search = useSearch();
  const page = search.get('page') ?? '';
  const space = search.get('workspace') ?? '';
  const state = STATES.some((one) => one.value === search.get('state')) ? search.get('state')! : 'open';

  function show(next: Record<string, string>) {
    const query = new URLSearchParams({ state, ...(space ? { workspace: space } : {}), ...(page ? { page } : {}), ...next });
    for (const [key, value] of [...query]) if (!value) query.delete(key);
    navigate(`/suggestions?${query}`);
  }

  const query = new URLSearchParams({ state, limit: '20', ...(space && !page ? { workspace: space } : {}) });
  const path = page ? `/v1/pages/${encodeURIComponent(page)}/suggestions?${query}` : `/v1/suggestions?${query}`;
  const list = usePaged<Suggestion>(allowed ? path : null);

  return (
    <>
      <PageHeader title="Suggestions">Changes that someone proposed. A person accepts or rejects them.</PageHeader>
      {!allowed ? (
        <EmptyState title="You cannot read pages">Ask someone who manages accounts for access.</EmptyState>
      ) : (
        <>
          <div className="dc-filters">
            <Select
              label="From workspace"
              value={page ? '' : space}
              onChange={(event) => show({ workspace: event.target.value, page: '' })}
            >
              <option value="">All workspaces</option>
              {spaces.map((one) => (
                <option key={one.key} value={one.key}>
                  {one.name}
                </option>
              ))}
            </Select>
            <Select label="State" value={state} onChange={(event) => show({ state: event.target.value })} options={STATES} />
          </div>
          {page && (
            <Banner
              title="Only the suggestions for one page are shown."
              action={
                <Button variant="secondary" onClick={() => show({ page: '' })}>
                  Show all
                </Button>
              }
            />
          )}
          <Loaded data={list.first}>
            {(found) =>
              found.length === 0 ? (
                <EmptyState
                  title={state === 'open' ? 'No suggestions are waiting' : `No suggestions were ${state}`}
                >
                  {state === 'open' ? 'When someone suggests a change to a page, it shows up here.' : undefined}
                </EmptyState>
              ) : (
                <ul className="dc-cards">
                  {found.map((one) => (
                    <li key={one.id}>
                      <Card listed={one} />
                    </li>
                  ))}
                </ul>
              )
            }
          </Loaded>
          <LoadMore list={list} />
        </>
      )}
    </>
  );
}

export function Card({ listed }: { listed: Suggestion }) {
  const { can } = useSession();
  const name = useNames();
  const path = `/v1/suggestions/${encodeURIComponent(listed.id)}`;
  // Read one by one, for whether it still fits the page.
  const one = useData(path, (signal) => api.get<Suggestion>(path, { signal }), { pollMs: 30_000 });
  const suggestion = one.data ?? listed;
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  const [rejecting, setRejecting] = useState(false);
  const attempt = useAttempt();
  const open = suggestion.state === 'open';
  const stale = open && suggestion.applies === false;

  async function accept() {
    setBusy(true);
    setError(undefined);
    try {
      await api.post(`${path}/accept`, undefined, { idempotencyKey: attempt.key(suggestion.id) });
      attempt.done();
    } catch (caught) {
      attempt.failed(caught);
      setError(caught);
    }
    await one.refetch();
    setBusy(false);
  }

  return (
    <article className="pl-panel pl-stack" aria-labelledby={`t-${suggestion.id}`}>
      <div className="dc-head">
        <h2 id={`t-${suggestion.id}`} className="subheading dc-wrap">
          <Link href={pageHref(suggestion.page)}>{suggestion.page_title}</Link>
        </h2>
        {suggestion.actor === 'agent' && <StatusTag tone="warning">By an agent</StatusTag>}
        {!open && (
          <StatusTag tone={suggestion.state === 'accepted' ? 'success' : 'neutral'}>
            {suggestion.state === 'accepted' ? 'Accepted' : 'Rejected'}
          </StatusTag>
        )}
      </div>
      <p className="pl-muted">
        {capital(actorName(suggestion.person, suggestion.actor, name))} suggested this. <Time value={suggestion.created_at} />
      </p>
      {suggestion.note && <p className="dc-wrap">{suggestion.note}</p>}
      {suggestion.edits.map((edit, index) => (
        <DiffView
          key={index}
          parts={diffLines(edit.find, edit.replace)}
          label={`Change ${index + 1} of ${suggestion.edits.length}, before and after`}
        />
      ))}
      {stale && (
        <Banner tone="warning" title="This suggestion no longer applies.">
          The page changed since it was written. Make the change yourself if it is still needed, and then reject this one.
        </Banner>
      )}
      {hasCode(error, 'suggestion_already_decided') ? (
        <Banner tone="warning" title="Someone else already decided on this suggestion." />
      ) : hasCode(error, 'suggestion_does_not_apply') ? (
        !stale && (
          <Banner tone="warning" title="This suggestion no longer applies.">
            The page is unchanged.
          </Banner>
        )
      ) : (
        error !== undefined && <ErrorState error={error} />
      )}
      {!open && (
        <p className="pl-muted" role="status">
          {suggestion.state === 'accepted' ? 'Accepted' : 'Rejected'}
          {suggestion.decided_by && ` by ${name(suggestion.decided_by)}`}
          {suggestion.decided_at && (
            <>
              . <Time value={suggestion.decided_at} />
            </>
          )}
          {suggestion.decision_note && `. “${suggestion.decision_note}”`}
        </p>
      )}
      {open && can('pages:write') && (
        <div className="pl-row">
          <Button busy={busy} disabled={stale} onClick={() => void accept()}>
            Accept<span className="pl-hidden"> the suggestion for {suggestion.page_title}</span>
          </Button>
          <Button variant="secondary" onClick={() => setRejecting(true)}>
            Reject<span className="pl-hidden"> the suggestion for {suggestion.page_title}</span>
          </Button>
        </div>
      )}
      {rejecting && (
        <RejectDialog
          path={path}
          onDone={() => {
            setRejecting(false);
            setError(undefined);
            void one.refetch();
          }}
          onClose={() => setRejecting(false)}
        />
      )}
    </article>
  );
}

function RejectDialog({ path, onDone, onClose }: { path: string; onDone: () => void; onClose: () => void }) {
  const [note, setNote] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  const attempt = useAttempt();

  async function reject(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(undefined);
    const body = note.trim() ? { note: note.trim() } : {};
    try {
      await api.post(`${path}/reject`, body, { idempotencyKey: attempt.key(body) });
      onDone();
    } catch (caught) {
      attempt.failed(caught);
      // The card shows who decided.
      if (hasCode(caught, 'suggestion_already_decided')) return onDone();
      setError(caught);
      setBusy(false);
    }
  }

  return (
    <Dialog open title="Reject suggestion" onClose={onClose}>
      <form className="pl-stack" onSubmit={reject}>
        {error !== undefined && <ErrorState error={error} />}
        <TextArea
          label="Note"
          hint="Optional. Why not, for whoever suggested it."
          value={note}
          onChange={(event) => setNote(event.target.value)}
          maxLength={500}
        />
        <Actions busy={busy} label="Reject" variant="danger" onCancel={onClose} />
      </form>
    </Dialog>
  );
}
