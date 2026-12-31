import { useEffect, useState, type FormEvent } from 'react';
import {
  Button,
  EmptyState,
  Link,
  Loaded,
  navigate,
  PageHeader,
  Select,
  TextField,
  useSearch,
  useSession,
} from '@polder/ui';
import { usePaged, type Found, type Space } from '../data';
import { KindTag, LoadMore } from '../parts';

export function SearchPage({ spaces }: { spaces: Space[] }) {
  const allowed = useSession().can('pages:read');
  const search = useSearch();
  const q = (search.get('q') ?? '').trim();
  const space = search.get('workspace') ?? '';
  const [text, setText] = useState(q);
  useEffect(() => setText(q), [q]);

  function show(nextQ: string, nextSpace: string) {
    const query = new URLSearchParams();
    if (nextQ) query.set('q', nextQ);
    if (nextSpace) query.set('workspace', nextSpace);
    navigate(`/search?${query}`);
  }

  function submit(event: FormEvent) {
    event.preventDefault();
    show(text.trim(), space);
  }

  const query = new URLSearchParams({ q, ...(space ? { workspace: space } : {}) });
  const results = usePaged<Found>(allowed && q ? `/v1/search?${query}` : null);
  const spaceName = (key: string) => spaces.find((one) => one.key === key)?.name ?? key;

  return (
    <>
      <PageHeader title="Search" />
      {!allowed ? (
        <EmptyState title="You cannot read pages">Ask someone who manages accounts for access.</EmptyState>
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
            <Select label="In workspace" value={space} onChange={(event) => show(q, event.target.value)}>
              <option value="">All workspaces</option>
              {spaces.map((one) => (
                <option key={one.key} value={one.key}>
                  {one.name}
                </option>
              ))}
            </Select>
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
                      Try fewer words, another spelling{space ? ', or all workspaces' : ''}.
                    </EmptyState>
                  ) : (
                    <ul className="dc-list">
                      {found.map((one) => (
                        <li key={one.link}>
                          <div className="dc-list__main">
                            <Link href={one.link}>
                              {one.title}
                              {one.heading && <span className="dc-result__heading"> › {one.heading}</span>}
                            </Link>
                            <span className="pl-muted">{spaceName(one.workspace)}</span>
                            {/* Plain text, as the server says: never read as Markdown or HTML. */}
                            <span>{one.excerpt}</span>
                          </div>
                          <KindTag kind={one.kind} />
                        </li>
                      ))}
                    </ul>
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
