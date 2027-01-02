/** The runbooks, and the archived pages of a workspace. */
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
  inWorkspace,
  useWorkspaces,
  ReadOnly,
} from '@polder/ui';
import { pagePath, usePaged, type Summary } from '../data';
import { LoadMore, Services } from '../parts';
import { PageList } from './HomePage';

export function RunbooksPage() {
  const allowed = useSession().can('pages:read');
  const service = useSearch().get('service') ?? '';
  const [text, setText] = useState(service);
  useEffect(() => setText(service), [service]);
  const query = new URLSearchParams({ kind: 'runbook', ...(service ? { service } : {}) });
  const { current } = useWorkspaces();
  const list = usePaged<Summary>(allowed ? inWorkspace(`/v1/pages?${query}`, current) : null);

  function filter(event: FormEvent) {
    event.preventDefault();
    navigate(text.trim() ? `/runbooks?service=${encodeURIComponent(text.trim())}` : '/runbooks');
  }

  return (
    <>
      <PageHeader title="Runbooks" column>Pages for when something breaks.</PageHeader>
      {!allowed ? (
        <EmptyState title="You cannot read pages">Ask an admin of your organisation.</EmptyState>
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
                  label="Runbooks"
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

export function ArchivedPage() {
  const { can } = useSession();
  const { current, canChange } = useWorkspaces();
  const list = usePaged<Summary>(can('pages:read') ? inWorkspace('/v1/pages?archived=true', current) : null);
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
    } catch (caught) {
      setError(caught);
    }
    await list.first.refetch();
    setBusy(undefined);
  }

  return (
    <>
      <PageHeader title="Archived pages" column>Nothing here is lost.</PageHeader>
      <ReadOnly />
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
              label="Archived pages"
              extra={(page) =>
                can('pages:write') &&
                canChange(page.workspace) && (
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
