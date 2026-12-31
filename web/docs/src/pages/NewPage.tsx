import { useEffect, useRef, useState, type FormEvent } from 'react';
import {
  api,
  Banner,
  Button,
  EmptyState,
  ErrorState,
  LinkButton,
  Loaded,
  navigate,
  PageHeader,
  useSearch,
  useSession,
  useWorkspaces,
} from '@polder/ui';
import { PageFields } from '../components/PageFields';
import { siblingsOf } from '../components/Placement';
import { pathTo } from '../components/Tree';
import { pageHref, serviceList, store, useAttempt, useTree, type FullPage, type TreeNode } from '../data';
import { draftKey, readDraft, useDraft, writeDraft, type Stored } from '../draft';
import { useLeaveGuard } from '../guard';

/** Past the end, so that a page is last until someone chooses. */
const LAST = '1000000';

export function NewPage() {
  const { can, person } = useSession();
  // All pages, also to find the workspace of the one that this goes under.
  const tree = useTree(null);
  const parent = useSearch().get('parent') ?? '';
  const key = draftKey(person.key, 'new');
  const [found, setFound] = useState(() => readDraft(key));
  const [start, setStart] = useState<Stored>();
  const [round, setRound] = useState(0);

  if (!can('pages:write')) {
    return <EmptyState title="You cannot write pages">Ask someone who manages accounts for access.</EmptyState>;
  }
  return (
    <>
      <PageHeader title="New page" />
      {found && (
        <Banner tone="progress" title="You have an unsaved new page.">
          <div className="pl-row">
            <Button
              onClick={() => {
                setStart(found);
                setFound(undefined);
                setRound(1);
              }}
            >
              Continue with it
            </Button>
            <Button
              variant="secondary"
              onClick={() => {
                store.remove(key);
                setFound(undefined);
              }}
            >
              Discard it
            </Button>
          </div>
        </Banner>
      )}
      {!found && (
        <Loaded data={tree}>
          {({ items }) => (
            <Writer key={round} tree={items} parent={parent} storeKey={key} start={start} />
          )}
        </Loaded>
      )}
    </>
  );
}

function Writer({ tree, parent, storeKey, start }: {
  tree: TreeNode[];
  parent: string;
  storeKey: string;
  start: Stored | undefined;
}) {
  const { open, many, chosen } = useWorkspaces();
  const above = parent ? pathTo(tree, parent)?.at(-1) : undefined;
  const draft = useDraft(
    {
      title: '',
      body: '',
      kind: 'page',
      services: '',
      parent,
      position: LAST,
      workspace: above?.workspace ?? chosen ?? '',
    },
    start?.typed,
  );
  const workspace = many ? draft.value('workspace') : open[0]?.key;
  // Without a workspace to filter on, such as when the list did not load, all pages.
  const pages = workspace === undefined ? tree : tree.filter((node) => node.workspace === workspace);
  const [note, setNote] = useState(start?.note ?? '');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  const attempt = useAttempt();
  const sent = useRef(false);
  const written = draft.changed.includes('title') || draft.changed.includes('body');
  const release = useLeaveGuard(written);

  useEffect(() => {
    if (!sent.current) writeDraft(storeKey, draft.typed, note);
  }, [storeKey, draft.typed, note]);

  async function save(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(undefined);
    const under = draft.value('parent');
    const position = Number(draft.value('position'));
    const body = {
      // A page under another one goes where that one is.
      ...(many && !under ? { workspace } : {}),
      title: draft.value('title').trim(),
      body: draft.value('body'),
      kind: draft.value('kind'),
      services: serviceList(draft.value('services')),
      parent: under || null,
      ...(position < siblingsOf(pages, under).length ? { position } : {}),
      ...(note.trim() ? { note: note.trim() } : {}),
    };
    try {
      const made = await api.post<FullPage>('/v1/pages', body, { idempotencyKey: attempt.key(body) });
      sent.current = true;
      store.remove(storeKey);
      release();
      navigate(pageHref(made.id));
    } catch (caught) {
      attempt.failed(caught);
      setError(caught);
      setBusy(false);
    }
  }

  return (
    <form className="pl-stack dc-form" onSubmit={save}>
      {error !== undefined && <ErrorState error={error} />}
      <PageFields
        draft={draft}
        tree={pages}
        onWorkspace={(key) => {
          draft.set('workspace', key);
          draft.set('parent', '');
          draft.set('position', LAST);
        }}
        base="/new"
        note={note}
        onNote={setNote}
        autoFocus
      />
      <div className="pl-row">
        <Button type="submit" busy={busy}>
          Make page
        </Button>
        <LinkButton variant="quiet" href={parent ? pageHref(parent) : '/'}>
          Cancel
        </LinkButton>
      </div>
    </form>
  );
}
