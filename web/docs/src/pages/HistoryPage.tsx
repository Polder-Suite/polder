/** Who changed what, one revision at a time, and going back to one. */
import { useState, type FormEvent } from 'react';
import {
  api,
  ApiError,
  Banner,
  Button,
  Dialog,
  ErrorState,
  Link,
  Loaded,
  navigate,
  PageHeader,
  Tabs,
  Time,
  useData,
  useSearch,
  useSession,
  useOpenedWorkspace,
  ReadOnly,
  useWorkspaces,
} from '@polder/ui';
import {
  actorName,
  capital,
  isConflict,
  pageHref,
  pagePath,
  useAttempt,
  useNames,
  usePage,
  usePaged,
  type Entry,
  type FullPage,
  type Revision,
} from '../data';
import { useOpenedCollection } from '../collections';
import { diffLines } from '../diff';
import { DocsFrame } from '../Frame';
import { Markdown } from '../markdown';
import { Actions, DiffView, LoadMore } from '../parts';
import { Breadcrumb, NotFound } from './PageView';

const FIELDS: Record<string, string> = {
  title: 'title',
  emoji: 'emoji',
  body: 'text',
  parent: 'place',
  position: 'position',
  kind: 'kind',
  services: 'services',
  workspace: 'workspace',
  collection: 'collection',
};

/** `Changed the title and text` */
export function what(entry: Entry): string {
  switch (entry.action) {
    case 'created':
      return 'Made the page';
    case 'archived':
      return 'Archived the page';
    case 'unarchived':
      return 'Brought the page back';
    case 'restored':
      return `Restored revision ${entry.restored_from}`;
    default: {
      const names = entry.changed.map((field) => FIELDS[field] ?? field);
      const last = names.pop();
      const list = names.length ? `${names.join(', ')} and ${last}` : (last ?? 'page');
      return entry.action === 'suggestion_accepted' ? `Accepted a suggestion for the ${list}` : `Changed the ${list}`;
    }
  }
}

export function HistoryPage({ id }: { id: string }) {
  const page = usePage(id);
  useOpenedWorkspace(id, page.data?.data.workspace);
  useOpenedCollection(id, page.data?.data.workspace, page.data?.data.collection);
  if (!page.data) {
    if (page.error instanceof ApiError && page.error.status === 404) return <NotFound id={id} />;
    return (
      <>
        <PageHeader title="History" />
        <Loaded data={page}>{() => null}</Loaded>
      </>
    );
  }
  const { data, etag } = page.data;
  return (
    <DocsFrame>
      <History key={data.revision} page={data} etag={etag} reload={page.refetch} />
    </DocsFrame>
  );
}

function History({ page, etag, reload }: { page: FullPage; etag: string | null; reload: () => Promise<void> }) {
  const name = useNames();
  const asked = Number(useSearch().get('rev'));
  const number = Number.isInteger(asked) && asked > 0 ? asked : page.revision;
  const list = usePaged<Entry>(`${pagePath(page.id)}/revisions?limit=50`);
  return (
    <>
      <Breadcrumb page={page} current="History" />
      <PageHeader title={`History of ${page.title}`} />
      <ReadOnly workspace={page.workspace} />
      <div className="pl-columns dc-history">
        <RevisionView key={number} page={page} number={number} etag={etag} reload={reload} />
        <section aria-labelledby="revisions" className="pl-stack">
          <h2 id="revisions" className="subheading">
            Revisions, newest first
          </h2>
          <Loaded data={list.first}>
            {(entries) => (
              <ol className="dc-list">
                {entries.map((entry) => (
                  <li key={entry.revision}>
                    <div className="dc-list__main">
                      <Link
                        href={`${pageHref(page.id)}/history?rev=${entry.revision}`}
                        aria-current={entry.revision === number ? 'true' : undefined}
                      >
                        Revision {entry.revision}: {what(entry)}
                      </Link>
                      <span className="pl-muted">
                        {capital(actorName(entry.person, entry.actor, name))}. <Time value={entry.at} />
                      </span>
                      {entry.note && <span>{entry.note}</span>}
                    </div>
                  </li>
                ))}
              </ol>
            )}
          </Loaded>
          <LoadMore list={list} />
        </section>
      </div>
    </>
  );
}

function RevisionView({ page, number, etag, reload }: {
  page: FullPage;
  number: number;
  etag: string | null;
  reload: () => Promise<void>;
}) {
  const { can } = useSession();
  const path = `${pagePath(page.id)}/revisions/${number}`;
  const revision = useData(path, (signal) => api.get<Revision>(path, { signal }));
  const beforePath = number > 1 ? `${pagePath(page.id)}/revisions/${number - 1}` : null;
  const before = useData(beforePath, (signal) => api.get<Revision>(beforePath!, { signal }));
  const [tab, setTab] = useState(number > 1 ? 'Changes' : 'Text');
  const [confirming, setConfirming] = useState(false);
  const { canChange } = useWorkspaces();
  const restorable =
    can('pages:write') && canChange(page.workspace) && page.archived_at === null && number !== page.revision;

  return (
    <section aria-labelledby="revision" className="pl-stack">
      <div className="dc-head">
        <h2 id="revision" className="heading">
          Revision {number}
          {number === page.revision && <span className="pl-muted"> (current)</span>}
        </h2>
        {restorable && (
          <Button variant="secondary" onClick={() => setConfirming(true)}>
            Restore this revision
          </Button>
        )}
      </div>
      <Loaded data={revision}>
        {(shown) =>
          number === 1 ? (
            <Shown page={page} revision={shown} />
          ) : (
            <Tabs label="Show" items={['Changes', 'Text']} value={tab} onChange={setTab}>
              {tab === 'Text' ? (
                <Shown page={page} revision={shown} />
              ) : (
                <Loaded data={before}>{(old) => <Changes before={old} after={shown} />}</Loaded>
              )}
            </Tabs>
          )
        }
      </Loaded>
      {confirming && (
        <RestoreDialog page={page} number={number} etag={etag} reload={reload} onClose={() => setConfirming(false)} />
      )}
    </section>
  );
}

function Shown({ page, revision }: { page: FullPage; revision: Revision }) {
  return (
    <div className="pl-panel pl-stack">
      <p className="subheading dc-wrap">
        {revision.emoji && `${revision.emoji} `}
        {revision.title}
      </p>
      {revision.body.trim() ? (
        <Markdown text={revision.body} base={pageHref(page.id)} />
      ) : (
        <p className="pl-muted">No text.</p>
      )}
    </div>
  );
}

function Changes({ before, after }: { before: Revision; after: Revision }) {
  const fields: [string, string, string][] = [
    ['Title', before.title, after.title],
    ['Emoji', before.emoji ?? '', after.emoji ?? ''],
    ['Kind', before.kind, after.kind],
    ['Services', before.services.join(', '), after.services.join(', ')],
  ];
  const changed = fields.filter(([, from, to]) => from !== to);
  return (
    <div className="pl-stack">
      <p className="pl-muted">Compared with revision {before.revision}.</p>
      {changed.map(([label, from, to]) => (
        <p key={label} className="dc-wrap">
          {label}: <del>{from || 'nothing'}</del> is now <ins>{to || 'nothing'}</ins>
        </p>
      ))}
      {after.changed.some((field) => field === 'parent' || field === 'position') && (
        <p>The place in the tree changed.</p>
      )}
      {after.changed.includes('workspace') && <p>The page moved to another workspace.</p>}
      {after.changed.includes('collection') && !after.changed.includes('workspace') && <p>The page moved to another collection.</p>}
      {after.changed.includes('archived_at') && <p>The page was archived or brought back.</p>}
      <DiffView parts={diffLines(before.body, after.body)} label="Changes in the text" />
    </div>
  );
}

function RestoreDialog({ page, number, etag, reload, onClose }: {
  page: FullPage;
  number: number;
  etag: string | null;
  reload: () => Promise<void>;
  onClose: () => void;
}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  const attempt = useAttempt();

  async function restore(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(undefined);
    try {
      await api.post(`${pagePath(page.id)}/revisions/${number}/restore`, undefined, {
        ifMatch: etag ?? undefined,
        idempotencyKey: attempt.key(etag),
      });
      attempt.done();
      navigate(`${pageHref(page.id)}/history`);
      await reload();
      onClose();
    } catch (caught) {
      attempt.failed(caught);
      setError(caught);
      if (isConflict(caught)) await reload();
      setBusy(false);
    }
  }

  return (
    <Dialog open title={`Restore revision ${number}`} onClose={onClose}>
      <form className="pl-stack" onSubmit={restore}>
        {isConflict(error) ? (
          <Banner tone="warning" title="Someone else changed this page.">
            Nothing was restored. Look at the newest revision and try again.
          </Banner>
        ) : (
          error !== undefined && <ErrorState error={error} />
        )}
        <p>
          This makes a new revision with the title, text, kind and services of revision {number}. The page stays where it is,
          and what is there now stays in the history.
        </p>
        <Actions busy={busy} label="Restore" onCancel={onClose} />
      </form>
    </Dialog>
  );
}
