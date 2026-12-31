/** The runbooks, and the archived pages of a space. */
import { useEffect, useState, type FormEvent } from 'react';
import {
  api,
  Button,
  EmptyState,
  ErrorState,
  KEY_PATTERN,
  Loaded,
  navigate,
  PageHeader,
  TextField,
  useSearch,
  useSession,
} from '@polder/ui';
import { announceChange, pagePath, usePaged, type Space, type Summary } from '../data';
import { LoadMore, Services } from '../parts';
import { PageList } from './HomePage';

export function RunbooksPage() {
  const allowed = useSession().can('pages:read');
  const service = useSearch().get('service') ?? '';
  const [text, setText] = useState(service);
  useEffect(() => setText(service), [service]);
  const query = new URLSearchParams({ kind: 'runbook', ...(service ? { service } : {}) });
  const list = usePaged<Summary>(allowed ? `/v1/pages?${query}` : null);

  function filter(event: FormEvent) {
    event.preventDefault();
    navigate(text.trim() ? `/runbooks?service=${encodeURIComponent(text.trim())}` : '/runbooks');
  }

  return (
    <>
      <PageHeader title="Runbooks">Pages for when something breaks, in every space.</PageHeader>
      {!allowed ? (
        <EmptyState title="You cannot read pages">Ask someone who manages accounts for access.</EmptyState>
      ) : (
        <>
          <form className="dc-filters" onSubmit={filter}>
            <TextField
              label="Service"
              hint="The key of a service, such as checkout-api."
              value={text}
              onChange={(event) => setText(event.target.value.toLowerCase())}
              pattern={KEY_PATTERN}
              title="Lowercase letters, digits, hyphens and underscores"
              maxLength={64}
            />
            <Button type="submit" variant="secondary">
              Filter
            </Button>
            {service && (
              <Button variant="quiet" onClick={() => navigate('/runbooks')}>
                Show all
              </Button>
            )}
          </form>
          <Loaded data={list.first}>
            {(pages) =>
              pages.length === 0 ? (
                <EmptyState title={service ? `No runbooks for ${service}` : 'There are no runbooks yet'}>
                  A page becomes a runbook when you set its kind to Runbook.
                </EmptyState>
              ) : (
                <PageList
                  pages={pages}
                  extra={(page) => (page.services.length > 0 ? <Services keys={page.services} /> : null)}
                />
              )
            }
          </Loaded>
          <LoadMore list={list} />
        </>
      )}
    </>
  );
}

export function ArchivedPage({ space }: { space: Space }) {
  const { can } = useSession();
  const list = usePaged<Summary>(
    can('pages:read') ? `/v1/pages?space=${encodeURIComponent(space.key)}&archived=true` : null,
  );
  const [busy, setBusy] = useState<string>();
  const [error, setError] = useState<unknown>();
  const [done, setDone] = useState<string>();

  async function bringBack(page: Summary) {
    setBusy(page.id);
    setError(undefined);
    setDone(undefined);
    try {
      await api.post(`${pagePath(page.id)}/unarchive`);
      setDone(page.title);
      announceChange();
    } catch (caught) {
      setError(caught);
    }
    await list.first.refetch();
    setBusy(undefined);
  }

  return (
    <>
      <PageHeader title="Archived pages">Of the space {space.name}. Nothing here is lost.</PageHeader>
      <p role="status" className="pl-muted">
        {done && `“${done}” is back in the tree.`}
      </p>
      {error !== undefined && <ErrorState error={error} />}
      <Loaded data={list.first}>
        {(pages) =>
          pages.length === 0 ? (
            <EmptyState title="There are no archived pages" />
          ) : (
            <PageList
              pages={pages}
              extra={(page) =>
                can('pages:write') && (
                  <Button variant="secondary" busy={busy === page.id} onClick={() => void bringBack(page)}>
                    Bring back<span className="pl-hidden"> {page.title}</span>
                  </Button>
                )
              }
            />
          )
        }
      </Loaded>
      <LoadMore list={list} />
    </>
  );
}
