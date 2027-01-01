/**
 * Changing a page, or suggesting a change. Nothing that was typed is thrown away
 * unasked: it is kept in this browser, and when someone else changes the same
 * thing the person sees both and chooses.
 */
import { useEffect, useRef, useState, type FormEvent } from 'react';
import {
  api,
  ApiError,
  Banner,
  Button,
  EmptyState,
  ErrorState,
  LinkButton,
  Loaded,
  navigate,
  PageHeader,
  TextArea,
  Time,
  useSession,
  useOpenedWorkspace,
  ReadOnly,
  useWorkspaces,
} from '@polder/ui';
import { useOpenedCollection } from '../collections';
import { PageFields, type Field } from '../components/PageFields';
import { siblingsOf } from '../components/Placement';
import {
  isConflict,
  pageHref,
  pagePath,
  serviceList,
  store,
  useAttempt,
  usePage,
  useTree,
  type FullPage,
  type TreeNode,
} from '../data';
import { combine, diffLines, smallEdits } from '../diff';
import { draftKey, readDraft, useDraft, writeDraft, type Stored } from '../draft';
import { useLeaveGuard } from '../guard';
import { saveKey } from '../keys';
import { useWidth } from '../width';
import { DiffView } from '../parts';
import { Breadcrumb, NotFound } from './PageView';

const POLL_MS = 15_000;

export function EditPage({ id }: { id: string }) {
  const { can, person } = useSession();
  const page = usePage(id, POLL_MS);
  // All pages, because its workspace is only known when the page is there.
  const tree = useTree(null);
  useOpenedWorkspace(id, page.data?.data.workspace);
  useOpenedCollection(id, page.data?.data.workspace, page.data?.data.collection);
  const key = draftKey(person.key, id);
  const { canChange } = useWorkspaces();
  // What this browser had when the page was opened. `null` once that is settled.
  const [found, setFound] = useState(() => readDraft(key) ?? null);
  const [start, setStart] = useState<Stored>();

  if (!page.data) {
    if (page.error instanceof ApiError && page.error.status === 404) return <NotFound id={id} />;
    return (
      <>
        <PageHeader title="Edit" />
        <Loaded data={page}>{() => null}</Loaded>
      </>
    );
  }
  const current = page.data.data;
  const header = (
    <>
      <Breadcrumb page={current} current="Edit" />
      <PageHeader title={`Edit ${current.title}`} />
    </>
  );
  if (!can('pages:write') || !canChange(current.workspace)) {
    return (
      <>
        {header}
        <EmptyState title="You cannot change this page" action={<LinkButton href={pageHref(id)}>Back to the page</LinkButton>} />
        <ReadOnly workspace={current.workspace} />
      </>
    );
  }
  if (found) {
    return (
      <>
        {header}
        <Banner tone="progress" title="You have unsaved changes to this page.">
          <p>
            They were kept in this browser{found.at && <> <Time value={found.at} /></>}.
          </p>
          <div className="pl-row">
            <Button
              onClick={() => {
                setStart(found);
                setFound(null);
              }}
            >
              Continue with them
            </Button>
            <Button
              variant="secondary"
              onClick={() => {
                store.remove(key);
                setFound(null);
              }}
            >
              Discard them
            </Button>
          </div>
        </Banner>
      </>
    );
  }
  return (
    <>
      {page.error !== undefined && <ErrorState error={page.error} onRetry={() => void page.refetch()} />}
      <Loaded data={tree}>
        {({ items }) => (
          <Editor
            page={current}
            etag={page.data!.etag}
            reload={page.refetch}
            tree={items}
            storeKey={key}
            start={start}
          />
        )}
      </Loaded>
    </>
  );
}

const WORDS: Record<Field, string> = {
  title: 'title',
  emoji: 'emoji',
  body: 'text',
  kind: 'kind',
  services: 'services',
  parent: 'place in the tree',
  position: 'position',
};

const valuesOf = (page: FullPage): Record<Field, string> => ({
  title: page.title,
  emoji: page.emoji ?? '',
  body: page.body,
  kind: page.kind,
  services: page.services.join(', '),
  parent: page.parent ?? '',
  position: String(page.position),
});

function Editor({ page, etag, reload, tree, storeKey, start }: {
  page: FullPage;
  etag: string | null;
  reload: () => Promise<void>;
  tree: TreeNode[];
  storeKey: string;
  start: Stored | undefined;
}) {
  const current = valuesOf(page);
  const width = useWidth();
  const draft = useDraft(current, start?.typed);
  const pages = tree.filter((node) => node.collection === page.collection);
  const [note, setNote] = useState(start?.note ?? '');
  const [aside, setAside] = useState(start?.aside);
  const [busy, setBusy] = useState<'save' | 'suggest' | 'overwrite'>();
  const [error, setError] = useState<unknown>();
  const attempt = useAttempt();
  const sent = useRef(false);
  const href = pageHref(page.id);
  const dirty = draft.changed.length > 0 || aside !== undefined;
  const release = useLeaveGuard(dirty);
  const archived = page.archived_at !== null;
  const conflicted = draft.conflicts.length > 0;
  // A suggestion is only about the text.
  const onlyText = draft.changed.length === 1 && draft.changed[0] === 'body';

  useEffect(() => {
    if (!sent.current) writeDraft(storeKey, draft.typed, note, aside);
  }, [storeKey, draft.typed, note, aside]);

  function leave(to: string) {
    sent.current = true;
    store.remove(storeKey);
    release();
    navigate(to);
  }

  async function save(event: FormEvent) {
    event.preventDefault();
    if (conflicted || archived) return;
    if (draft.changed.length === 0 && aside === undefined) return leave(href);
    setBusy('save');
    setError(undefined);
    try {
      await api.patch(pagePath(page.id), changesTo(page, new Set(draft.changed)), { ifMatch: etag ?? undefined });
      return leave(href);
    } catch (caught) {
      if (isConflict(caught)) await reload();
      setError(caught);
    }
    setBusy(undefined);
  }

  /** What was typed, on top of the page as it is now. What others changed in the same places is replaced. */
  async function overwrite() {
    setBusy('overwrite');
    setError(undefined);
    try {
      const latest = await api.getWithETag<FullPage>(pagePath(page.id));
      const saved = valuesOf(latest.data);
      const changed = new Set(
        (Object.keys(saved) as Field[]).filter((field) => {
          const mine = draft.typed[field];
          return mine !== undefined && mine.value !== saved[field];
        }),
      );
      if (changed.size > 0) {
        await api.patch(pagePath(page.id), changesTo(latest.data, changed), { ifMatch: latest.etag ?? undefined });
      }
      return leave(href);
    } catch (caught) {
      if (isConflict(caught)) await reload();
      setError(caught);
    }
    setBusy(undefined);
  }

  /** The request that changes these fields of `base` to what was typed. */
  function changesTo(base: FullPage, changed: Set<string>) {
    const changes: Record<string, unknown> = {};
    if (changed.has('title')) changes.title = draft.value('title').trim();
    if (changed.has('emoji')) changes.emoji = draft.value('emoji') || null;
    if (changed.has('body')) changes.edits = smallEdits(base.body, draft.value('body'));
    if (changed.has('kind')) changes.kind = draft.value('kind');
    if (changed.has('services')) changes.services = serviceList(draft.value('services'));
    if (changed.has('parent')) changes.parent = draft.value('parent') || null;
    if (changed.has('parent') || changed.has('position')) {
      const end = siblingsOf(pages, draft.value('parent'), page.id).length;
      changes.position = Math.min(Number(draft.value('position')), end);
    }
    if (note.trim()) changes.note = note.trim();
    return changes;
  }

  async function suggest() {
    setBusy('suggest');
    setError(undefined);
    const body = {
      edits: smallEdits(page.body, draft.value('body')),
      revision: page.revision,
      ...(note.trim() ? { note: note.trim() } : {}),
    };
    try {
      await api.post(`${pagePath(page.id)}/suggestions`, body, { idempotencyKey: attempt.key(body) });
      return leave(`${href}?suggested=1`);
    } catch (caught) {
      attempt.failed(caught);
      await reload();
      setError(caught);
    }
    setBusy(undefined);
  }

  return (
    <form className={width.wide ? 'dc-writing dc-writing--wide pl-stack' : 'dc-writing pl-stack'} onSubmit={save} onKeyDown={saveKey}>
      <h1 className="pl-hidden">Edit {page.title}</h1>
      <PageFields
        draft={draft}
        tree={pages}
        page={page.id}
        note={note}
        onNote={setNote}
        focus="text"
        above={
          <>
            <Breadcrumb page={page} current="Edit" />
            {archived && (
              <Banner tone="warning" title="This page is archived.">
                Bring it back before you save. Your text is kept.
              </Banner>
            )}
            {error !== undefined && !isConflict(error) && <ErrorState error={error} />}
            {(isConflict(error) || conflicted) && (
              <Banner tone="warning" title="Someone else changed this page while you were editing.">
                <p>
                  Nothing was saved. Your text is still here.{' '}
                  {conflicted ? 'Choose below what to keep, or' : 'Save again, or'} overwrite theirs with yours. Their version
                  stays in the history.
                </p>
                <Button
                  variant="secondary"
                  busy={busy === 'overwrite'}
                  disabled={archived || busy !== undefined}
                  onClick={() => void overwrite()}
                >
                  Overwrite with mine
                </Button>
              </Banner>
            )}
            {draft.conflicts.map((field) =>
              field === 'body' ? (
                <TextConflict
                  key={field}
                  base={draft.base('body')}
                  mine={draft.value('body')}
                  theirs={current.body}
                  onCombine={(text) => draft.rebase('body', text)}
                  onMine={() => draft.rebase('body', draft.value('body'))}
                  onTheirs={() => {
                    setAside(draft.value('body'));
                    draft.useTheirs('body');
                  }}
                />
              ) : (
                <Banner key={field} tone="warning" title={`Someone else changed the ${WORDS[field]}.`}>
                  {(field === 'title' || field === 'emoji' || field === 'services' || field === 'kind') && (
                    <p className="dc-wrap">It is now saved as: {current[field] || 'nothing'}</p>
                  )}
                  <div className="pl-row">
                    <Button variant="secondary" onClick={() => draft.useTheirs(field)}>
                      Use theirs<span className="pl-hidden"> for the {WORDS[field]}</span>
                    </Button>
                    <Button variant="secondary" onClick={() => draft.rebase(field, draft.value(field))}>
                      Keep mine<span className="pl-hidden"> for the {WORDS[field]}</span>
                    </Button>
                  </div>
                </Banner>
              ),
            )}
            {aside !== undefined && (
              <Banner tone="progress" title="Your text was set aside.">
                <TextArea label="Your text" readOnly rows={8} value={aside} />
                <div className="pl-row dc-gap">
                  <Button
                    variant="secondary"
                    onClick={() => {
                      draft.rebase('body', aside);
                      setAside(undefined);
                    }}
                  >
                    Bring my text back
                  </Button>
                  <Button variant="quiet" onClick={() => setAside(undefined)}>
                    Throw it away
                  </Button>
                </div>
              </Banner>
            )}
          </>
        }
        actions={
          <>
            <Button type="submit" busy={busy === 'save'} disabled={conflicted || archived || busy !== undefined}>
              Save
            </Button>
            <Button
              variant="secondary"
              busy={busy === 'suggest'}
              disabled={!onlyText || conflicted || archived || busy !== undefined}
              onClick={() => void suggest()}
              aria-describedby="suggest-help"
              title="Leaves the change for someone to accept. Works when you changed only the text."
            >
              Suggest changes
            </Button>
            <LinkButton variant="quiet" href={href}>
              Close
            </LinkButton>
          </>
        }
        menu={
          dirty && (
            <Button variant="quiet" onClick={() => leave(href)}>
              Discard changes
            </Button>
          )
        }
      />
      <p id="suggest-help" className="pl-hidden">
        Save changes the page now. Suggest changes leaves it for someone to accept, and works when you changed only the text.
      </p>
    </form>
  );
}

/** Both of them wrote in the text. Shows what each changed. */
function TextConflict({ base, mine, theirs, onCombine, onMine, onTheirs }: {
  base: string;
  mine: string;
  theirs: string;
  onCombine: (text: string) => void;
  onMine: () => void;
  onTheirs: () => void;
}) {
  const both = combine(base, mine, theirs);
  return (
    <section className="dc-conflict pl-stack" aria-labelledby="conflict">
      <Banner tone="warning" title="Someone else changed the text.">
        {both === null
          ? 'You both changed the same lines, so they cannot be put together by themselves.'
          : 'Your changes and theirs are in different places, so they can be put together.'}
      </Banner>
      <h2 id="conflict" className="subheading">
        What they changed
      </h2>
      <DiffView parts={diffLines(base, theirs)} label="What they changed" />
      <h2 className="subheading">What you changed</h2>
      <DiffView parts={diffLines(base, mine)} label="What you changed" />
      <div className="pl-row">
        {both !== null && <Button onClick={() => onCombine(both)}>Put my changes into theirs</Button>}
        <Button variant="secondary" onClick={onMine}>
          Keep my text, replacing theirs
        </Button>
        <Button variant="secondary" onClick={onTheirs}>
          Use their text
        </Button>
      </div>
    </section>
  );
}
