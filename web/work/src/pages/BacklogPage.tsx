import { useState, type FormEvent } from 'react';
import {
  api,
  Avatar,
  Banner,
  Button,
  EmptyState,
  ErrorState,
  Link,
  Loaded,
  PageHeader,
  Select,
  StatusTag,
  useSession,
  ReadOnly,
  useWorkspaces,
  Row,
  Rows,
} from '@polder/ui';
import {
  isConflict,
  itemHref,
  TYPE_WORDS,
  useAttempt,
  useCycles,
  useNames,
  useOnChange,
  usePaged,
  type Item,
  type Project,
} from '../data';
import { LoadMore, PriorityLabel } from '../parts';

const MAX_BATCH = 100;

export function BacklogPage({ project }: { project: Project }) {
  const { can } = useSession();
  const canWrite = can('items:write') && useWorkspaces().canChange(project.workspace);
  const { name } = useNames();
  const cycles = useCycles(project.key);
  const list = usePaged<Item>(`/v1/items?project=${encodeURIComponent(project.key)}&cycle=none&limit=50`);
  useOnChange(() => void list.first.refetch());
  const open = (cycles.data ?? []).filter((cycle) => cycle.state !== 'completed');
  const [selected, setSelected] = useState<ReadonlySet<string>>(new Set());
  const [typedCycle, setCycle] = useState<string>();
  const cycle = typedCycle ?? open.find((one) => one.state === 'active')?.id ?? open.at(-1)?.id ?? '';
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  const [moved, setMoved] = useState<string>();
  const attempt = useAttempt();
  // Only what is on screen counts, so that nothing moves unseen.
  const chosen = (list.first.data ?? []).filter((item) => selected.has(item.key));

  function toggle(keys: string[], on: boolean) {
    setMoved(undefined);
    setSelected((old) => {
      const next = new Set(old);
      for (const key of keys) {
        if (on) next.add(key);
        else next.delete(key);
      }
      return next;
    });
  }

  async function put(event: FormEvent) {
    event.preventDefault();
    if (!cycle || chosen.length === 0 || chosen.length > MAX_BATCH) return;
    setBusy(true);
    setError(undefined);
    setMoved(undefined);
    const body = {
      operations: chosen.map((item) => ({ update: { key: item.key, version: item.version, cycle } })),
    };
    try {
      await api.post('/v1/items/batch', body, { idempotencyKey: attempt.key(body) });
      attempt.done();
      const to = open.find((one) => one.id === cycle)?.name ?? 'the cycle';
      setMoved(`${chosen.length === 1 ? '1 item' : `${chosen.length} items`} moved to ${to}.`);
      setSelected(new Set());
      await list.first.refetch();
    } catch (caught) {
      attempt.failed(caught);
      setError(caught);
      await list.first.refetch();
    }
    setBusy(false);
  }

  return (
    <>
      <PageHeader title="Backlog" column>Items that are not in a cycle, newest first.</PageHeader>
      <ReadOnly workspace={project.workspace} />
      {moved && <Banner tone="success">{moved}</Banner>}
      {isConflict(error) ? (
        <Banner tone="warning" title="Someone else changed one of these items.">
          Nothing was moved. The list is read again; check your selection and try once more.
        </Banner>
      ) : (
        error !== undefined && <ErrorState error={error} />
      )}
      <Loaded data={list.first}>
        {(items) =>
          items.length === 0 ? (
            <EmptyState title="The backlog is empty">{canWrite && 'Use Create to add an item.'}</EmptyState>
          ) : (
            <>
              {canWrite && (
                <form className="wk-select" onSubmit={put}>
                  <Button
                    variant="secondary"
                    onClick={() => toggle(items.map((item) => item.key), chosen.length < items.length)}
                  >
                    {chosen.length < items.length ? 'Select all shown' : 'Select none'}
                  </Button>
                  <span role="status">{chosen.length} selected</span>
                  {open.length > 0 ? (
                    <>
                      <Select
                        label="Cycle"
                        value={cycle}
                        onChange={(event) => setCycle(event.target.value)}
                        options={open.map((one) => ({
                          value: one.id,
                          label: one.state === 'active' ? `${one.name} (active)` : one.name,
                        }))}
                      />
                      <Button type="submit" busy={busy} disabled={chosen.length === 0 || chosen.length > MAX_BATCH}>
                        Put in cycle
                      </Button>
                    </>
                  ) : (
                    <span className="pl-muted">
                      <Link href="/cycles">Plan a cycle</Link> to put items in it.
                    </span>
                  )}
                  {chosen.length > MAX_BATCH && <span className="pl-muted">Choose at most {MAX_BATCH} at once.</span>}
                </form>
              )}
              <Rows label="Backlog">
                {items.map((item) => (
                  <Row
                    key={item.key}
                    lead={
                      canWrite && (
                        <input
                          className="wk-tick"
                          type="checkbox"
                          aria-label={`Select ${item.key}`}
                          checked={selected.has(item.key)}
                          onChange={(event) => toggle([item.key], event.target.checked)}
                        />
                      )
                    }
                    title={item.title}
                    href={itemHref(item.key)}
                    about={
                      <span className="wk-meta">
                        <span className="pl-key">{item.key}</span>
                        <span>{TYPE_WORDS[item.type]}</span>
                        <PriorityLabel priority={item.priority} />
                      </span>
                    }
                    side={
                      <>
                        <StatusTag
                          tone={
                            item.status_group === 'done'
                              ? 'success'
                              : item.status_group === 'doing'
                                ? 'progress'
                                : 'neutral'
                          }
                        >
                          {item.status}
                        </StatusTag>
                        <span className="wk-who">
                          {item.assignee && <Avatar name={name(item.assignee)} size={24} />}
                        </span>
                      </>
                    }
                  />
                ))}
              </Rows>
              <LoadMore list={list} />
            </>
          )
        }
      </Loaded>
    </>
  );
}
