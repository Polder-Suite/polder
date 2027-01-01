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
  useOpenedWorkspace,
  ReadOnly,
} from '@polder/ui';
import { useCollections, useOpenedCollection } from '../collections';
import { PageFields } from '../components/PageFields';
import { siblingsOf } from '../components/Placement';
import { pathTo } from '../components/Tree';
import { pageHref, serviceList, store, useAttempt, useTree, type FullPage, type TreeNode } from '../data';
import { draftKey, readDraft, useDraft, writeDraft, type Stored } from '../draft';
import { useLeaveGuard } from '../guard';
import { saveKey } from '../keys';
import { useWidth } from '../width';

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
  const { canMake } = useWorkspaces();

  if (!can('pages:write') || !canMake) {
    return (
      <>
        <EmptyState title="You cannot write pages" />
        <ReadOnly />
      </>
    );
  }
  return (
    <>
      {found && <PageHeader title="New page" />}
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
  const { current, canChange } = useWorkspaces();
  const width = useWidth();
  const asked = parent ? pathTo(tree, parent)?.at(-1) : undefined;
  // A link to write under a page leads into its workspace.
  useOpenedWorkspace(parent, asked?.workspace);
  useOpenedCollection(parent, asked?.workspace, asked?.collection);
  const collection = useCollections().current?.id;
  // Nothing new goes under a page that you cannot change.
  const above = asked && canChange(asked.workspace) ? asked : undefined;
  const draft = useDraft(
    {
      title: '',
      emoji: '',
      body: '',
      kind: 'page',
      services: '',
      parent: asked && !above ? '' : parent,
      position: LAST,
    },
    start?.typed,
  );
  // Without a workspace to filter on, such as when the list did not load, all pages.
  const here = current === null ? tree : tree.filter((node) => node.workspace === current);
  const pages = collection ? here.filter((node) => node.collection === collection) : here;
  // Switching the workspace or collection leaves a parent of the other one behind.
  const under = pages.some((node) => node.id === draft.value('parent')) ? draft.value('parent') : '';
  const [note, setNote] = useState(start?.note ?? '');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  const attempt = useAttempt();
  const sent = useRef(false);
  const written = draft.changed.includes('title') || draft.changed.includes('emoji') || draft.changed.includes('body');
  const release = useLeaveGuard(written);

  useEffect(() => {
    if (!sent.current) writeDraft(storeKey, draft.typed, note);
  }, [storeKey, draft.typed, note]);

  async function save(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(undefined);
    const position = Number(draft.value('position'));
    const body = {
      // A page under another one goes where that one is.
      ...(current !== null && !under ? { workspace: current } : {}),
      ...(collection && !under ? { collection } : {}),
      title: draft.value('title').trim(),
      ...(draft.value('emoji') ? { emoji: draft.value('emoji') } : {}),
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
    <form className={width.wide ? 'dc-writing dc-writing--wide pl-stack' : 'dc-writing pl-stack'} onSubmit={save} onKeyDown={saveKey}>
      <h1 className="pl-hidden">New page</h1>
      <PageFields
        draft={draft}
        tree={pages}
        note={note}
        onNote={setNote}
        focus="title"
        above={error !== undefined && <ErrorState error={error} />}
        actions={
          <>
            <Button type="submit" busy={busy}>
              Make page
            </Button>
            <LinkButton variant="quiet" href={parent ? pageHref(parent) : '/'}>
              Cancel
            </LinkButton>
          </>
        }
      />
    </form>
  );
}
