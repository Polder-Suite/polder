/** The collections and search in the header of Docs, and the button to make something, on top of its pages. */
import { useState, type FormEvent, type ReactNode } from 'react';
import { Button, Icon, Link, navigate, TextField, usePath, useSession, useWorkspaces } from '@polder/ui';
import { CollectionsMenu } from './components/CollectionsMenu';
import { CreateMenu } from './components/CreateMenu';

export function DocsHeader() {
  return (
    <>
      <CollectionsMenu />
      <HeaderSearch />
    </>
  );
}

export function HeaderSearch() {
  const [text, setText] = useState('');
  const path = usePath();
  // The search page has a field of its own.
  const shown = useSession().can('pages:read') && path !== '/search';
  function search(event: FormEvent) {
    event.preventDefault();
    const query = new URLSearchParams({ q: text.trim() });
    navigate(`/search?${query}`);
  }
  if (!shown) return null;
  return (
    <>
    {/* A narrow screen has no room for the field, so this leads to the one of the search page. */}
    <Link href="/search" className="pl-btn pl-btn--quiet pl-btn--icon dc-search-link" aria-label="Search pages">
      <Icon name="search" size={18} />
    </Link>
    <form role="search" className="dc-search" onSubmit={search}>
      <TextField label="Search pages" type="search" placeholder="Search" value={text} onChange={(event) => setText(event.target.value)} maxLength={200} required />
      <Button type="submit" variant="quiet" icon="search" label="Search" />
    </form>
    </>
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
  const makes = can('pages:write') && canMake && path !== '/new';
  return (
    <>
      <div className={makes ? 'dc-content dc-content--create pl-stack' : 'dc-content pl-stack'}>{children}</div>
      {makes && <CreateMenu under={under} />}
    </>
  );
}
