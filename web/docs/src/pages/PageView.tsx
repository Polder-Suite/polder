/** One page: its text, where it is, who changed it and what can be done with it. */
import { useEffect, useRef, useState, type FormEvent } from 'react';
import {
  api,
  ApiError,
  Banner,
  Button,
  Dialog,
  EmptyState,
  ErrorState,
  Icon,
  Link,
  LinkButton,
  Loaded,
  navigate,
  PageHeader,
  Time,
  useData,
  useSearch,
  withBase,
  useSession,
  type Page,
  useOpenedWorkspace,
  MoveWorkspace,
  useWorkspaces,
  ReadOnly,
} from '@polder/ui';
import { EmojiPicker } from '../components/EmojiPicker';
import { MoreMenu } from '../components/MoreMenu';
import { useCollections, useOpenedCollection } from '../collections';
import { MoveDialog } from '../components/MoveDialog';
import { pathTo } from '../components/Tree';
import {
  actorName,
  hasCode,
  isConflict,
  pageHref,
  pagePath,
  useAttempt,
  useHash,
  useNames,
  usePage,
  useTree,
  type FullPage,
  type Suggestion,
} from '../data';
import { draftKey, readDraft } from '../draft';
import { DocsFrame } from '../Frame';
import { Markdown } from '../markdown';
import { Actions, Crumbs, KindTag, Services } from '../parts';
import { useWidth } from '../width';

export function NotFound({ id }: { id: string }) {
  return (
    <>
      <PageHeader title="Page not found" />
      <EmptyState title={`There is no page ${id}`} action={<LinkButton href="/">Go to the pages</LinkButton>}>
        Check the address, or search for it.
      </EmptyState>
    </>
  );
}

export function PageView({ id }: { id: string }) {
  const page = usePage(id);
  useOpenedWorkspace(id, page.data?.data.workspace);
  useOpenedCollection(id, page.data?.data.workspace, page.data?.data.collection);
  if (!page.data) {
    if (page.error instanceof ApiError && page.error.status === 404) return <NotFound id={id} />;
    return (
      <>
        <PageHeader title="Page" />
        <Loaded data={page}>{() => null}</Loaded>
      </>
    );
  }
  const found = page.data.data;
  return (
    <DocsFrame page={found.id} workspace={found.workspace}>
      {page.error !== undefined && <ErrorState error={page.error} onRetry={() => void page.refetch()} />}
      <Found page={found} etag={page.data.etag} reload={page.refetch} />
    </DocsFrame>
  );
}

function scrollToSection(anchor: string) {
  const heading = document.getElementById(`s-${anchor}`);
  if (!heading) return false;
  heading.scrollIntoView?.({ block: 'start' });
  heading.focus({ preventScroll: true });
  return true;
}

export function Breadcrumb({ page, current }: { page: FullPage; current?: string }) {
  const { many, name } = useWorkspaces();
  const tree = useTree(page.workspace);
  const collection = useCollections().all.find((one) => one.id === page.collection);
  const above = (tree.data && pathTo(tree.data.items, page.id)?.slice(0, -1)) ?? [];
  return (
    <Crumbs>
      {[
        <Link key="home" href="/">
          {many ? name(page.workspace) : 'Pages'}
        </Link>,
        collection && <span key="collection">{collection.name}</span>,
        ...above.map((node) => (
          <Link key={node.id} href={pageHref(node.id)}>
            {node.title}
          </Link>
        )),
        current ? (
          <Link key="page" href={pageHref(page.id)}>
            {page.title}
          </Link>
        ) : (
          <span key="page" aria-current="page">
            {page.title}
          </span>
        ),
        current && <span key="now">{current}</span>,
      ]}
    </Crumbs>
  );
}

function Found({ page, etag, reload }: { page: FullPage; etag: string | null; reload: () => Promise<void> }) {
  const { can, person } = useSession();
  const name = useNames();
  const width = useWidth();
  const hash = useHash();
  const suggested = useSearch().has('suggested');
  const [dialog, setDialog] = useState<'move' | 'archive' | null>(null);
  const [copied, setCopied] = useState<{ link: string; done: boolean }>();
  const [error, setError] = useState<unknown>();
  const [busy, setBusy] = useState(false);
  // Only where the contents are above the text, so that they do not push it down.
  const [contents, setContents] = useState(false);
  const scrolled = useRef<string>(undefined);
  const archived = page.archived_at !== null;
  const { canChange } = useWorkspaces();
  const canWrite = can('pages:write') && canChange(page.workspace);
  const draft = readDraft(draftKey(person.key, page.id));
  const open = useData(`${pagePath(page.id)}/suggestions`, (signal) =>
    api.get<Page<Suggestion>>(`${pagePath(page.id)}/suggestions?state=open&limit=200`, { signal }), { pollMs: 30_000 });
  const waiting = open.data?.items.length ?? 0;

  // Once per anchor, so that a refresh of the page does not move someone who has scrolled on.
  useEffect(() => {
    if (!hash) scrolled.current = undefined;
    else if (scrolled.current !== hash && scrollToSection(hash)) scrolled.current = hash;
  }, [hash, page]);

  async function copy(anchor?: string) {
    const link = `${window.location.origin}${withBase(pageHref(page.id))}${anchor ? `#${encodeURIComponent(anchor)}` : ''}`;
    if (anchor) {
      navigate(`${pageHref(page.id)}#${encodeURIComponent(anchor)}`, { replace: true });
      scrolled.current = anchor;
    }
    try {
      await navigator.clipboard.writeText(link);
      setCopied({ link, done: true });
    } catch {
      setCopied({ link, done: false });
    }
  }

  async function decorate(emoji: string) {
    setBusy(true);
    setError(undefined);
    try {
      await api.patch(pagePath(page.id), { emoji: emoji || null }, { ifMatch: etag ?? undefined });
    } catch (caught) {
      setError(caught);
    }
    await reload();
    setBusy(false);
  }

  async function bringBack() {
    setBusy(true);
    setError(undefined);
    try {
      await api.post(`${pagePath(page.id)}/unarchive`, undefined, { ifMatch: etag ?? undefined });
    } catch (caught) {
      setError(caught);
    }
    await reload();
    setBusy(false);
  }

  return (
    <article className={width.wide ? 'dc-page dc-page--wide' : 'dc-page'}>
      <div className="dc-page__layout">
        <div className="dc-page__head pl-stack">
          <header className="dc-pagetop">
            <Breadcrumb page={page} />
            <div className="dc-title">
              {canWrite && !archived && <EmojiPicker value={page.emoji ?? ''} busy={busy} onChange={(emoji) => void decorate(emoji)} />}
              <h1>
                {!(canWrite && !archived) && page.emoji && `${page.emoji} `}
                {page.title}
              </h1>
              <div className="dc-title__actions">
                {canWrite && !archived && <LinkButton href={`${pageHref(page.id)}/edit`}>Edit</LinkButton>}
                <Button variant="quiet" icon={width.wide ? 'narrow' : 'widen'} label={width.label} title={width.label} onClick={width.toggle} />
                <MoreMenu>
                  <LinkButton variant="quiet" href={`${pageHref(page.id)}/history`}>
                    History
                  </LinkButton>
                  <Button variant="quiet" icon="link" onClick={() => void copy()}>
                    Copy link
                  </Button>
                  {canWrite && !archived && (
                    <>
                      <Button variant="quiet" onClick={() => setDialog('move')}>
                        Move
                      </Button>
                      <MoveWorkspace
                        what={page.title}
                        workspace={page.workspace}
                        along="Pages under this one move along, with their history and suggestions. It goes to the top of the tree."
                        onMove={async (workspace) => {
                          await api.patch(pagePath(page.id), { workspace }, { ifMatch: etag ?? undefined });
                          await reload();
                        }}
                      />
                      <Button variant="quiet" onClick={() => setDialog('archive')}>
                        Archive
                      </Button>
                    </>
                  )}
                </MoreMenu>
              </div>
            </div>
            <div className="dc-meta">
              <KindTag kind={page.kind} />
              <span>
                Changed by {actorName(page.updated_by, page.updated_actor, name)}. <Time value={page.updated_at} />
              </span>
              <Link href={`${pageHref(page.id)}/history`}>
                {page.revision === 1 ? '1 revision' : `${page.revision} revisions`}
              </Link>
              {page.services.length > 0 && (
                <span>
                  Services: <Services keys={page.services} />
                </span>
              )}
              {waiting > 0 && (
                <Link href={`/suggestions?page=${encodeURIComponent(page.id)}`}>
                  {waiting === 1 ? '1 suggestion is waiting.' : `${waiting}${open.data?.next_cursor ? ' or more' : ''} suggestions are waiting.`}
                </Link>
              )}
            </div>
          </header>
          <ReadOnly workspace={page.workspace} />
          {archived && (
            <Banner
              tone="warning"
              title="This page is archived."
              action={
                canWrite && (
                  <Button variant="secondary" busy={busy} onClick={() => void bringBack()}>
                    Bring back
                  </Button>
                )
              }
            >
              It is not in the tree, search or runbooks.
            </Banner>
          )}
          {error !== undefined && <ErrorState error={error} />}
          {draft && canWrite && !archived && (
            <Banner tone="progress" title="You have unsaved changes to this page." action={<LinkButton variant="secondary" href={`${pageHref(page.id)}/edit`}>Continue editing</LinkButton>}>
              They are kept in this browser.
            </Banner>
          )}
          {suggested && <Banner tone="success" title="Your suggestion was sent.">It changes the page when someone accepts it.</Banner>}
          <div role="status">
            {copied && (
              <p className="dc-copied">
                {copied.done ? 'Link copied.' : 'Copy this link:'} <span className="code dc-wrap">{copied.link}</span>
              </p>
            )}
          </div>
        </div>
        {page.sections.length > 1 && (
          <nav className="dc-toc" aria-labelledby="toc">
            <h2 id="toc" className="body-strong">
              On this page
            </h2>
            <button
              type="button"
              className="dc-toc__toggle body-strong"
              aria-expanded={contents}
              onClick={() => setContents(!contents)}
            >
              On this page
              <Icon name="chevron" />
            </button>
            <ul className={contents ? undefined : 'dc-toc--closed'}>
              {page.sections.map((section) => (
                <li key={section.anchor} className={`dc-toc__${Math.min(section.level, 3)}`}>
                  <Link
                    href={`${pageHref(page.id)}#${encodeURIComponent(section.anchor)}`}
                    aria-current={hash === section.anchor ? 'location' : undefined}
                    // Again for the same heading, which does not change the address.
                    onClick={() => scrollToSection(section.anchor)}
                  >
                    {section.heading}
                  </Link>
                </li>
              ))}
            </ul>
          </nav>
        )}
        <div className="dc-page__text">
          {page.body.trim() ? (
            <Markdown
              text={page.body}
              base={pageHref(page.id)}
              sections={page.sections}
              onHeading={(anchor) => void copy(anchor)}
            />
          ) : (
            <p className="pl-muted">This page has no text yet.</p>
          )}
        </div>
      </div>
      {dialog === 'move' && <MoveDialog page={page} etag={etag} reload={reload} onClose={() => setDialog(null)} />}
      <ArchiveDialog open={dialog === 'archive'} page={page} etag={etag} reload={reload} onClose={() => setDialog(null)} />
    </article>
  );
}

function ArchiveDialog({ open, page, etag, reload, onClose }: {
  open: boolean;
  page: FullPage;
  etag: string | null;
  reload: () => Promise<void>;
  onClose: () => void;
}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  const attempt = useAttempt();

  async function archive(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(undefined);
    try {
      await api.post(`${pagePath(page.id)}/archive`, undefined, {
        ifMatch: etag ?? undefined,
        idempotencyKey: attempt.key(etag),
      });
      attempt.done();
      onClose();
    } catch (caught) {
      attempt.failed(caught);
      setError(caught);
    }
    await reload();
    setBusy(false);
  }

  return (
    <Dialog open={open} title="Archive this page" onClose={onClose}>
      <form className="pl-stack" onSubmit={archive}>
        {isConflict(error) ? (
          <Banner tone="warning" title="Someone else changed this page.">
            It was not archived. Check it and try again.
          </Banner>
        ) : hasCode(error, 'page_has_children') ? (
          <Banner tone="danger" title="There are pages under this one.">
            Move or archive those first, so that none of them disappears unnoticed.
          </Banner>
        ) : (
          error !== undefined && <ErrorState error={error} />
        )}
        <p>
          “{page.title}” leaves the tree, search and runbooks. Nothing is lost, and you can bring it back from the archived
          pages.
        </p>
        <Actions busy={busy} label="Archive" variant="danger" onCancel={onClose} />
      </form>
    </Dialog>
  );
}
