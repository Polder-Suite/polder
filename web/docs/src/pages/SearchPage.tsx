import { useEffect, useState, type FormEvent } from 'react';
import {
  Button,
  EmptyState,
  Loaded,
  inWorkspace,
  navigate,
  PageHeader,
  TextField,
  useSearch,
  useSession,
  useWorkspaces,
  Row,
  Rows,
} from '@polder/ui';
import { usePaged, type Found } from '../data';
import { KindTag, LoadMore } from '../parts';

export function SearchPage() {
  const allowed = useSession().can('pages:read');
  const search = useSearch();
  const q = (search.get('q') ?? '').trim();
  const { current, many } = useWorkspaces();
  const [text, setText] = useState(q);
  useEffect(() => setText(q), [q]);

  function submit(event: FormEvent) {
    event.preventDefault();
    navigate(text.trim() ? `/search?${new URLSearchParams({ q: text.trim() })}` : '/search');
  }

  const query = new URLSearchParams({ q });
  const results = usePaged<Found>(allowed && q ? inWorkspace(`/v1/search?${query}`, current) : null);

  return (
    <>
      <PageHeader title="Search" column />
      {!allowed ? (
        <EmptyState title="You cannot read pages">Ask an admin of your organisation.</EmptyState>
      ) : (
        <>
          <form role="search" className="dc-filters" onSubmit={submit}>
            <TextField
              label="Words to find"
              hint='All words must be in one section. "Quotes", OR and -word work.'
              type="search"
              value={text}
              onChange={(event) => setText(event.target.value)}
              maxLength={200}
              required
              autoFocus={!q}
            />
            <Button type="submit" icon="search">
              Search
            </Button>
          </form>
          {q && (
            <Loaded data={results.first}>
              {(found) => (
                <>
                  <p role="status" className="pl-muted">
                    {found.length === 0
                      ? ''
                      : `${found.length}${results.hasMore ? ' or more' : ''} ${found.length === 1 ? 'result' : 'results'} for “${q}”.`}
                  </p>
                  {found.length === 0 ? (
                    <EmptyState title={`Nothing found for “${q}”`}>
                      Try fewer words, another spelling{many ? ', or another workspace' : ''}.
                    </EmptyState>
                  ) : (
                    <Rows label="Results">
                      {found.map((one) => (
                        <Row
                          key={one.link}
                          title={
                            <>
                              {one.title}
                              {one.heading && <span className="dc-result__heading"> › {one.heading}</span>}
                            </>
                          }
                          href={one.link}
                          side={one.kind === 'runbook' && <KindTag kind={one.kind} />}
                        >
                          {/* Plain text, as the server says: never read as Markdown or HTML. */}
                          <p>{one.excerpt}</p>
                        </Row>
                      ))}
                    </Rows>
                  )}
                  <LoadMore list={results} />
                </>
              )}
            </Loaded>
          )}
        </>
      )}
    </>
  );
}
