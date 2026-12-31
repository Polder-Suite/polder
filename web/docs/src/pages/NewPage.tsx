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
} from '@polder/ui';
import { PageFields } from '../components/PageFields';
import { siblingsOf } from '../components/Placement';
import { homeHref, pageHref, serviceList, store, useAttempt, useTree, type FullPage, type Space, type TreeNode } from '../data';
import { draftKey, readDraft, useDraft, writeDraft, type Stored } from '../draft';
import { useLeaveGuard } from '../guard';

/** Past the end, so that a page is last until someone chooses. */
const LAST = '1000000';

export function NewPage({ space }: { space: Space }) {
  const { can, person } = useSession();
  const tree = useTree(space.key);
  const parent = useSearch().get('parent') ?? '';
  const key = draftKey(person.key, `new.${space.key}`);
  const [found, setFound] = useState(() => readDraft(key));
  const [start, setStart] = useState<Stored>();
  const [round, setRound] = useState(0);

  if (!can('pages:write')) {
    return <EmptyState title="You cannot write pages">Ask someone who manages accounts for access.</EmptyState>;
  }
  return (
    <>
      <PageHeader title="New page">In the workspace {space.name}.</PageHeader>
      {found && (
        <Banner tone="progress" title="You have an unsaved new page in this workspace.">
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
            <Writer key={round} space={space.key} tree={items} parent={parent} storeKey={key} start={start} />
          )}
        </Loaded>
      )}
    </>
  );
}

function Writer({ space, tree, parent, storeKey, start }: {
  space: string;
  tree: TreeNode[];
  parent: string;
  storeKey: string;
  start: Stored | undefined;
}) {
  const draft = useDraft({ title: '', body: '', kind: 'page', services: '', parent, position: LAST }, start?.typed);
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
      workspace: space,
      title: draft.value('title').trim(),
      body: draft.value('body'),
      kind: draft.value('kind'),
      services: serviceList(draft.value('services')),
      parent: under || null,
      ...(position < siblingsOf(tree, under).length ? { position } : {}),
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
      <PageFields draft={draft} tree={tree} base="/new" note={note} onNote={setNote} autoFocus />
      <div className="pl-row">
        <Button type="submit" busy={busy}>
          Make page
        </Button>
        <LinkButton variant="quiet" href={parent ? pageHref(parent) : homeHref(space)}>
          Cancel
        </LinkButton>
      </div>
    </form>
  );
}
