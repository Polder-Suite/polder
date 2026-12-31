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
} from '@polder/ui';
import { MoveDialog } from '../components/MoveDialog';
import { pathTo } from '../components/Tree';
import {
  actorName,
  announceChange,
  hasCode,
  homeHref,
  isConflict,
  pageHref,
  pagePath,
  useAttempt,
  useHash,
  useNames,
  usePage,
  useSpaces,
  useTree,
  type FullPage,
  type Suggestion,
} from '../data';
import { draftKey, readDraft } from '../draft';
import { SpaceFrame } from '../Frame';
import { Markdown } from '../markdown';
import { Actions, Crumbs, KindTag, Services } from '../parts';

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
    <SpaceFrame asked={found.space} tree={{ current: found.id }}>
      {page.error !== undefined && <ErrorState error={page.error} onRetry={() => void page.refetch()} />}
      <Found page={found} etag={page.data.etag} reload={page.refetch} />
    </SpaceFrame>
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
  const spaces = useSpaces();
  const tree = useTree(page.space);
  const name = spaces.data?.find((space) => space.key === page.space)?.name ?? page.space;
  const above = (tree.data && pathTo(tree.data.items, page.id)?.slice(0, -1)) ?? [];
  return (
    <Crumbs>
      {[
        <Link key="space" href={homeHref(page.space)}>
          {name}
        </Link>,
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
  const hash = useHash();
  const suggested = useSearch().has('suggested');
  const [dialog, setDialog] = useState<'move' | 'archive' | null>(null);
  const [copied, setCopied] = useState<{ link: string; done: boolean }>();
  const [error, setError] = useState<unknown>();
  const [busy, setBusy] = useState(false);
  const scrolled = useRef<string>(undefined);
  const archived = page.archived_at !== null;
  const canWrite = can('pages:write');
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

  async function bringBack() {
    setBusy(true);
    setError(undefined);
    try {
      await api.post(`${pagePath(page.id)}/unarchive`, undefined, { ifMatch: etag ?? undefined });
      announceChange();
    } catch (caught) {
      setError(caught);
    }
    await reload();
    setBusy(false);
  }

  return (
    <article className="pl-stack">
      <Breadcrumb page={page} />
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
      {waiting > 0 && (
        <Banner
          tone="progress"
          title={waiting === 1 ? '1 suggestion is waiting.' : `${waiting}${open.data?.next_cursor ? ' or more' : ''} suggestions are waiting.`}
          action={
            <LinkButton variant="secondary" href={`/suggestions?page=${encodeURIComponent(page.id)}&space=${encodeURIComponent(page.space)}`}>
              Read them
            </LinkButton>
          }
        />
      )}
      <PageHeader title={page.title}>
        Changed by {actorName(page.updated_by, page.updated_actor, name)}. <Time value={page.updated_at} />
      </PageHeader>
      {(page.kind === 'runbook' || page.services.length > 0) && (
        <div className="pl-row">
          <KindTag kind={page.kind} />
          {page.services.length > 0 && (
            <span>
              <span className="pl-muted">Services: </span>
              <Services keys={page.services} />
            </span>
          )}
        </div>
      )}
      <div className="pl-row dc-actions">
        {canWrite && !archived && (
          <LinkButton href={`${pageHref(page.id)}/edit`}>Edit</LinkButton>
        )}
        <LinkButton variant="secondary" href={`${pageHref(page.id)}/history`}>
          History
        </LinkButton>
        <Button variant="secondary" icon="link" onClick={() => void copy()}>
          Copy link
        </Button>
        {canWrite && !archived && (
          <>
            <Button variant="quiet" onClick={() => setDialog('move')}>
              Move
            </Button>
            <Button variant="quiet" onClick={() => setDialog('archive')}>
              Archive
            </Button>
          </>
        )}
      </div>
      <div role="status">
        {copied && (
          <p className="dc-copied">
            {copied.done ? 'Link copied.' : 'Copy this link:'} <span className="code dc-wrap">{copied.link}</span>
          </p>
        )}
      </div>
      <div className="dc-reading-room">
        <div className="dc-reading">
          {page.sections.length > 1 && (
            <nav className="dc-toc" aria-labelledby="toc">
              <h2 id="toc" className="body-strong">
                On this page
              </h2>
              <ul>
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
          <div className="dc-reading__text">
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
      announceChange();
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
