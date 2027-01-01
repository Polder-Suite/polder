import { useState, type FormEvent } from 'react';
import {
  api,
  ApiError,
  Avatar,
  Banner,
  Button,
  Dialog,
  EmptyState,
  ErrorState,
  Link,
  LinkButton,
  Loaded,
  navigate,
  PageHeader,
  Select,
  TextArea,
  TextField,
  Time,
  useData,
  useSession,
  useOpenedWorkspace,
  ReadOnly,
  useWorkspaces,
} from '@polder/ui';
import {
  etagOf,
  isConflict,
  itemPath,
  PRIORITIES,
  PRIORITY_WORDS,
  serviceList,
  TYPE_WORDS,
  TYPES,
  useAttempt,
  useCycles,
  useNames,
  useOnChange,
  type Comment,
  type Cycle,
  type HistoryEntry,
  type Item,
  type Project,
} from '../data';
import { useDraft } from '../draft';
import { AnyFrame } from '../Frame';
import { actorName, capital, historySentence } from '../history';
import { Actions, Conflict } from '../parts';

export const POLL_MS = 15_000;

export function ItemPage({ itemKey }: { itemKey: string }) {
  const project = itemKey.slice(0, itemKey.lastIndexOf('-'));
  return <AnyFrame asked={project}>{(found) => <Found itemKey={itemKey} project={found?.key === project ? found : undefined} />}</AnyFrame>;
}

function Found({ itemKey, project }: { itemKey: string; project: Project | undefined }) {
  const path = itemPath(itemKey);
  const item = useData(path, (signal) => api.getWithETag<Item>(path, { signal }), { pollMs: POLL_MS });
  const comments = useData(`${path}/comments`, (signal) => api.all<Comment>(`${path}/comments?limit=200`, { signal }), {
    pollMs: POLL_MS,
  });
  const history = useData(`${path}/history`, (signal) => api.all<HistoryEntry>(`${path}/history?limit=200`, { signal }), {
    pollMs: POLL_MS,
  });
  const cycles = useCycles(project?.key ?? null);

  function reload() {
    void comments.refetch();
    void history.refetch();
    return item.refetch();
  }
  useOnChange(() => void reload());
  useOpenedWorkspace(itemKey, item.data?.data.workspace);

  if (item.data === undefined) {
    if (item.error instanceof ApiError && item.error.status === 404) {
      return (
        <>
          <PageHeader title="Item not found" />
          <EmptyState title={`There is no item ${itemKey}`} action={<LinkButton href="/">Go to the board</LinkButton>}>
            {history.data ? 'It was deleted. Its history is below.' : undefined}
          </EmptyState>
          {history.data && <History entries={history.data} cycles={cycles.data ?? []} />}
        </>
      );
    }
    return (
      <>
        <PageHeader title={itemKey} />
        <Loaded data={item}>{() => null}</Loaded>
      </>
    );
  }

  const { data: found, etag } = item.data;
  return (
    <>
      <p>
        <Link href="/">Board</Link> <span className="pl-muted">/</span> <span className="pl-key">{found.key}</span>{' '}
      </p>
      <ReadOnly workspace={found.workspace} />
      {item.error !== undefined && <ErrorState error={item.error} onRetry={() => void item.refetch()} />}
      <PageHeader title={found.title}>
        {TYPE_WORDS[found.type]}, made by <Maker item={found} />. <Time value={found.created_at} />.
      </PageHeader>
      <div className="pl-columns">
        <div className="wk-sections">
          <Text item={found} etag={etag} reload={reload} />
          <Comments itemKey={found.key} workspace={found.workspace} comments={comments} onAdded={() => void reload()} />
          <section aria-labelledby="history">
            <h2 id="history" className="heading">
              History
            </h2>
            <Loaded data={history}>{(entries) => <History entries={entries} cycles={cycles.data ?? []} />}</Loaded>
          </section>
        </div>
        <aside className="wk-aside">
          <Fields item={found} etag={etag} project={project} cycles={cycles.data ?? []} reload={reload} />
        </aside>
      </div>
    </>
  );
}

function Maker({ item }: { item: Item }) {
  const { name } = useNames();
  return <>{actorName(item.created_by, item.created_actor, name)}</>;
}

interface Editing {
  item: Item;
  etag: string | null;
  reload: () => Promise<void>;
}

/** The description and the services, and the form for them and the title. */
function Text({ item, etag, reload }: Editing) {
  const { canChange } = useWorkspaces();
  const canWrite = useSession().can('items:write') && canChange(item.workspace);
  const [editing, setEditing] = useState(false);
  return (
    <section aria-labelledby="description">
      <div className="wk-sectionhead">
        <h2 id="description" className="heading">
          Description
        </h2>
        {canWrite && !editing && (
          <Button variant="secondary" onClick={() => setEditing(true)}>
            Edit<span className="pl-hidden"> title, description and services</span>
          </Button>
        )}
      </div>
      {editing ? (
        <TextForm item={item} etag={etag} reload={reload} onClose={() => setEditing(false)} />
      ) : (
        <>
          {item.description ? (
            <p className="wk-text">{item.description}</p>
          ) : (
            <p className="pl-muted">No description.</p>
          )}
          <p>
            <span className="pl-muted">Services: </span>
            {item.services.length ? <span className="code wk-wrap">{item.services.join(', ')}</span> : 'none'}
          </p>
        </>
      )}
    </section>
  );
}

function TextForm({ item, etag, reload, onClose }: Editing & { onClose: () => void }) {
  const draft = useDraft({
    title: item.title,
    description: item.description ?? '',
    services: item.services.join(', '),
  });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  const [warnings, setWarnings] = useState<string[]>();

  async function save(event: FormEvent) {
    event.preventDefault();
    if (draft.conflicts.length > 0) return;
    if (draft.changed.length === 0) return onClose();
    setBusy(true);
    setError(undefined);
    const body: Record<string, unknown> = {};
    for (const field of draft.changed) {
      if (field === 'title') body.title = draft.value('title').trim();
      else if (field === 'description') body.description = draft.value('description') || null;
      else body.services = serviceList(draft.value('services'));
    }
    try {
      const saved = await api.patch<{ warnings: string[] }>(itemPath(item.key), body, { ifMatch: etag ?? undefined });
      await reload();
      if (saved.warnings.length) {
        draft.clear();
        setWarnings(saved.warnings);
      } else {
        return onClose();
      }
    } catch (caught) {
      if (isConflict(caught)) await reload();
      setError(caught);
    }
    setBusy(false);
  }

  if (warnings) {
    return (
      <div className="pl-stack">
        <Banner tone="success" title="Saved.">
          {warnings.join(' ')}
        </Banner>
        <div>
          <Button onClick={onClose}>Done</Button>
        </div>
      </div>
    );
  }

  const theirs = { title: item.title, description: item.description ?? '', services: item.services.join(', ') };
  return (
    <form className="pl-stack" onSubmit={save}>
      {isConflict(error) ? (
        <Banner tone="warning" title="Someone else changed this item while you were editing.">
          Nothing was saved. Your text is still here. Check it and save again.
        </Banner>
      ) : (
        error !== undefined && <ErrorState error={error} />
      )}
      {draft.conflicts.map((field) => (
        <Conflict
          key={field}
          field={field}
          theirs={theirs[field] || 'Nothing'}
          onTheirs={() => draft.useTheirs(field)}
          onMine={() => draft.keepMine(field)}
        />
      ))}
      <TextField
        label="Title"
        value={draft.value('title')}
        onChange={(event) => draft.set('title', event.target.value)}
        maxLength={200}
        required
        autoFocus
      />
      <TextArea
        label="Description"
        hint="Markdown."
        rows={10}
        value={draft.value('description')}
        onChange={(event) => draft.set('description', event.target.value)}
      />
      <TextField
        label="Services"
        hint="Service keys, separated by commas or spaces."
        value={draft.value('services')}
        onChange={(event) => draft.set('services', event.target.value)}
      />
      <Actions busy={busy} label="Save" disabled={draft.conflicts.length > 0} onCancel={onClose} />
    </form>
  );
}

/** The fields that are saved as soon as they are chosen. */
function Fields({ item, etag, project, cycles, reload }: Editing & { project: Project | undefined; cycles: Cycle[] }) {
  const { can, person: me } = useSession();
  const { people, name } = useNames();
  const offered = people.filter((person) => !person.deleted);
  const { canChange } = useWorkspaces();
  const canWrite = can('items:write') && canChange(item.workspace);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  const [deleting, setDeleting] = useState(false);

  async function save(change: () => Promise<unknown>) {
    setBusy(true);
    setError(undefined);
    try {
      await change();
    } catch (caught) {
      setError(caught);
    }
    await reload();
    setBusy(false);
  }

  const ifMatch = { ifMatch: etag ?? etagOf(item.version) };
  const patch = (body: object) => save(() => api.patch(itemPath(item.key), body, ifMatch));
  const statuses = project?.statuses ?? [{ id: item.status_id, name: item.status, group: item.status_group }];
  const cycle = cycles.find((one) => one.id === item.cycle);
  const disabled = busy || !canWrite;

  return (
    <div className="pl-stack wk-panel">
      <h2 className="pl-hidden">Details</h2>
      {isConflict(error) ? (
        <Banner tone="warning" title="Someone else changed this item.">
          Your choice was not saved. These are the values now; choose again if you still want to.
        </Banner>
      ) : (
        error !== undefined && <ErrorState error={error} />
      )}
      <Select
        label="Status"
        disabled={disabled}
        value={item.status_id}
        onChange={(event) =>
          void save(() => api.post(`${itemPath(item.key)}/move`, { status: event.target.value }, ifMatch))
        }
        options={statuses.map((status) => ({ value: status.id, label: status.name }))}
      />
      <Select
        label="Assignee"
        disabled={disabled}
        value={item.assignee ?? ''}
        onChange={(event) => void patch({ assignee: event.target.value || null })}
      >
        <option value="">Nobody</option>
        {offered.map((person) => (
          <option key={person.key} value={person.key}>
            {person.key === me.key ? `${person.name} (me)` : person.name}
          </option>
        ))}
        {item.assignee && !offered.some((person) => person.key === item.assignee) && (
          <option value={item.assignee}>{name(item.assignee)}</option>
        )}
      </Select>
      <Select
        label="Priority"
        disabled={disabled}
        value={item.priority}
        onChange={(event) => void patch({ priority: event.target.value })}
        options={PRIORITIES.map((value) => ({ value, label: PRIORITY_WORDS[value] }))}
      />
      <Select
        label="Type"
        disabled={disabled}
        value={item.type}
        onChange={(event) => void patch({ type: event.target.value })}
        options={TYPES.map((value) => ({ value, label: TYPE_WORDS[value] }))}
      />
      <Select
        label="Cycle"
        disabled={disabled}
        value={item.cycle ?? ''}
        onChange={(event) => void patch({ cycle: event.target.value || null })}
      >
        <option value="">Backlog</option>
        {cycles
          .filter((one) => one.state !== 'completed' || one.id === item.cycle)
          .map((one) => (
            <option key={one.id} value={one.id}>
              {one.state === 'completed' ? `${one.name} (completed)` : one.name}
            </option>
          ))}
        {item.cycle && !cycle && <option value={item.cycle}>{item.cycle}</option>}
      </Select>
      <p className="pl-muted">
        Changed <Time value={item.updated_at} />
      </p>
      {canWrite && (
        <div>
          <Button variant="secondary" onClick={() => setDeleting(true)}>
            Delete item
          </Button>
        </div>
      )}
      {deleting && <DeleteDialog item={item} ifMatch={ifMatch.ifMatch} reload={reload} onClose={() => setDeleting(false)} />}
    </div>
  );
}

function DeleteDialog({ item, ifMatch, reload, onClose }: {
  item: Item;
  ifMatch: string;
  reload: () => Promise<void>;
  onClose: () => void;
}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();

  async function remove(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(undefined);
    try {
      await api.delete(itemPath(item.key), { ifMatch });
      navigate('/');
    } catch (caught) {
      if (isConflict(caught)) await reload();
      setError(caught);
      setBusy(false);
    }
  }

  return (
    <Dialog open title={`Delete ${item.key}?`} onClose={onClose}>
      <form className="pl-stack" onSubmit={remove}>
        {isConflict(error) ? (
          <Banner tone="warning" title="Someone else changed this item.">
            It was not deleted. Close this to look at it, or delete it anyway.
          </Banner>
        ) : (
          error !== undefined && <ErrorState error={error} />
        )}
        <p className="wk-wrap">
          “{item.title}” and its comments are removed for good. Its history stays, and the key is not used again.
        </p>
        <Actions busy={busy} label="Delete" variant="danger" onCancel={onClose} />
      </form>
    </Dialog>
  );
}

function Comments({ itemKey, workspace, comments, onAdded }: {
  itemKey: string;
  workspace: string;
  comments: ReturnType<typeof useData<Comment[]>>;
  onAdded: () => void;
}) {
  const { canChange } = useWorkspaces();
  const canWrite = useSession().can('items:write') && canChange(workspace);
  const { name } = useNames();
  const [text, setText] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  const attempt = useAttempt();

  async function add(event: FormEvent) {
    event.preventDefault();
    if (!text.trim()) return;
    setBusy(true);
    setError(undefined);
    const body = { text };
    try {
      await api.post(`${itemPath(itemKey)}/comments`, body, { idempotencyKey: attempt.key(body) });
      attempt.done();
      setText('');
      onAdded();
    } catch (caught) {
      attempt.failed(caught);
      setError(caught);
    }
    setBusy(false);
  }

  return (
    <section aria-labelledby="comments">
      <h2 id="comments" className="heading">
        Comments
      </h2>
      <Loaded data={comments}>
        {(all) =>
          all.length === 0 ? (
            <p className="pl-muted">No comments yet.</p>
          ) : (
            <ul className="wk-comments">
              {all.map((comment) => {
                const who = capital(actorName(comment.person, comment.actor, name));
                return (
                  <li key={comment.id}>
                    <Avatar name={comment.person ? name(comment.person) : who} decorative />
                    <div>
                      <p>
                        <strong>{who}</strong>{' '}
                        <span className="pl-muted">
                          <Time value={comment.created_at} />
                        </span>
                      </p>
                      <p className="wk-text">{comment.text}</p>
                    </div>
                  </li>
                );
              })}
            </ul>
          )
        }
      </Loaded>
      {canWrite && (
        <form className="pl-stack" onSubmit={add}>
          {error !== undefined && <ErrorState error={error} />}
          <TextArea label="Add a comment" value={text} onChange={(event) => setText(event.target.value)} maxLength={20000} />
          <div>
            <Button type="submit" busy={busy} disabled={!text.trim()}>
              Comment
            </Button>
          </div>
        </form>
      )}
    </section>
  );
}

function History({ entries, cycles }: { entries: HistoryEntry[]; cycles: Cycle[] }) {
  const { name } = useNames();
  const names = { person: name, cycle: (id: string) => cycles.find((one) => one.id === id)?.name ?? 'a cycle' };
  return (
    <ol className="wk-history">
      {entries.map((entry, index) => (
        <li key={index}>
          <span className="wk-wrap">{historySentence(entry, names)}</span>{' '}
          <span className="pl-muted">
            <Time value={entry.at} />
          </span>
        </li>
      ))}
    </ol>
  );
}
