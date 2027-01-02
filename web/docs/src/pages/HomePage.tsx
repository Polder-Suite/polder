import {
  EmptyState,
  inWorkspace,
  LinkButton,
  Loaded,
  PageHeader,
  Time,
  useSession,
  useWorkspaces,
  ReadOnly,
  Icon,
  Row,
  Rows,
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
      <PageHeader title={collection?.name ?? (many && current !== null ? name(current) : 'Pages')} column />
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
                <PageList pages={pages} label="Pages" />
                <LoadMore list={list} />
              </section>
            )
          }
        </Loaded>
      )}
    </>
  );
}

export function PageList({
  pages,
  label,
  extra,
}: {
  pages: Summary[];
  label: string;
  extra?: (page: Summary) => React.ReactNode;
}) {
  const name = useNames();
  return (
    <Rows label={label}>
      {pages.map((page) => (
        <Row
          key={page.id}
          lead={
            <span className="dc-mark" aria-hidden="true">
              {page.emoji ?? <Icon name="page" />}
            </span>
          }
          title={page.title}
          href={pageHref(page.id)}
          about={
            <>
              Changed by {actorName(page.updated_by, page.updated_actor, name)}. <Time value={page.updated_at} />
            </>
          }
          side={
            (page.kind === 'runbook' || extra) && (
              <>
                <KindTag kind={page.kind} />
                {extra?.(page)}
              </>
            )
          }
        />
      ))}
    </Rows>
  );
}
