/** Search and the button to make a page, above the pages of Docs. */
import { useState, type FormEvent, type ReactNode } from 'react';
import { Button, LinkButton, navigate, TextField, usePath, useSession, useWorkspaces } from '@polder/ui';

function SearchField() {
  const [text, setText] = useState('');
  function search(event: FormEvent) {
    event.preventDefault();
    const query = new URLSearchParams({ q: text.trim() });
    navigate(`/search?${query}`);
  }
  return (
    <form role="search" className="dc-bar__search" onSubmit={search}>
      <TextField label="Search pages" type="search" placeholder="Search pages" value={text} onChange={(event) => setText(event.target.value)} maxLength={200} required />
      <Button type="submit" variant="secondary" icon="search" label="Search" />
    </form>
  );
}

export function DocsFrame({ page, workspace, children }: {
  /** The page on screen. A new one goes under it. */
  page?: string;
  /** Where that page is. In one that you cannot change, a new one goes elsewhere. */
  workspace?: string;
  children: ReactNode;
}) {
  const { can } = useSession();
  const path = usePath();
  const { canMake, canChange } = useWorkspaces();
  const under = page && canChange(workspace) ? page : undefined;
  return (
    <>
      <div className="dc-bar">
        {path !== '/search' && can('pages:read') && <SearchField />}
        {can('pages:write') && canMake && path !== '/new' && (
          <LinkButton icon="plus" href={under ? `/new?parent=${encodeURIComponent(under)}` : '/new'} className="dc-bar__create">
            New page
          </LinkButton>
        )}
      </div>
      <div className="dc-content pl-stack">{children}</div>
    </>
  );
}
