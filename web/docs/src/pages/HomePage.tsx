import {
  EmptyState,
  inWorkspace,
  Link,
  LinkButton,
  Loaded,
  PageHeader,
  Time,
  useSession,
  useWorkspaces,
  ReadOnly,
} from '@polder/ui';
import { useCollections } from '../collections';
import { actorName, pageHref, useNames, usePaged, type Summary } from '../data';
import { KindTag, LoadMore } from '../parts';

export function HomePage() {
  const { can } = useSession();
  const { current, many, name, canMake } = useWorkspaces();
  const collections = useCollections();
  const collection = collections.current;
  // Not before it is known which collection that is.
  const path = !can('pages:read') || collections.loading
    ? null
    : collection
      ? `/v1/pages?collection=${encodeURIComponent(collection.id)}`
      : inWorkspace('/v1/pages', current);
  const list = usePaged<Summary>(path);
  return (
    <>
      <PageHeader title={collection?.name ?? (many && current !== null ? name(current) : 'Pages')} />
      <ReadOnly />
      {!can('pages:read') ? (
        <EmptyState title="You cannot read pages">Ask an admin of your organisation.</EmptyState>
      ) : (
        <Loaded data={list.first}>
          {(pages) =>
            pages.length === 0 ? (
              <EmptyState
                title={collection ? 'This collection has no pages yet' : many ? 'This workspace has no pages yet' : 'There are no pages yet'}
                action={
                  can('pages:write') &&
                  canMake && (
                    <LinkButton size="large" href="/new">
                      Write the first page
                    </LinkButton>
                  )
                }
              >
                Pages are written in Markdown. A runbook is a page for when something breaks.
              </EmptyState>
            ) : (
              <section aria-labelledby="all" className="pl-stack">
                <h2 id="all" className="heading">
                  Pages, newest first
                </h2>
                <PageList pages={pages} />
                <LoadMore list={list} />
              </section>
            )
          }
        </Loaded>
      )}
    </>
  );
}

export function PageList({ pages, extra }: { pages: Summary[]; extra?: (page: Summary) => React.ReactNode }) {
  const name = useNames();
  return (
    <ul className="dc-list">
      {pages.map((page) => (
        <li key={page.id}>
          <div className="dc-list__main">
            <Link href={pageHref(page.id)}>{page.title}</Link>
            <span className="pl-muted">
              Changed by {actorName(page.updated_by, page.updated_actor, name)}. <Time value={page.updated_at} />
            </span>
          </div>
          <KindTag kind={page.kind} />
          {extra?.(page)}
        </li>
      ))}
    </ul>
  );
}
