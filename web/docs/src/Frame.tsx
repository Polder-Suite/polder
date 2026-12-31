/** Which workspace a page shows, with search and the button to make a page above it. */
import { useState, type FormEvent, type ReactNode } from 'react';
import {
  Button,
  LinkButton,
  Loaded,
  navigate,
  TextField,
  usePath,
  useSearch,
  useSession,
} from '@polder/ui';
import { store, STORED_SPACE, useShowSpace, useSpaces, type Space } from './data';

function SearchField({ space }: { space: string | undefined }) {
  const [text, setText] = useState('');
  function search(event: FormEvent) {
    event.preventDefault();
    const query = new URLSearchParams({ q: text.trim() });
    navigate(`/search?${query}`);
  }
  if (!space) return null;
  return (
    <form role="search" className="dc-bar__search" onSubmit={search}>
      <TextField label="Search all pages" type="search" value={text} onChange={(event) => setText(event.target.value)} maxLength={200} required />
      <Button type="submit" variant="secondary" icon="search" label="Search" />
    </form>
  );
}

function Bar({ current, parent }: {
  current: Space;
  /** A new page goes under this one. */
  parent?: string;
}) {
  const { can } = useSession();
  const path = usePath();
  const query = new URLSearchParams({ workspace: current.key, ...(parent ? { parent } : {}) });
  return (
    <div className="dc-bar">
      {path !== '/search' && can('pages:read') && <SearchField space={current.key} />}
      {can('pages:write') && !current.archived && path !== '/new' && (
        <LinkButton icon="plus" href={`/new?${query}`} className="dc-bar__create">
          New page
        </LinkButton>
      )}
    </div>
  );
}

interface FrameProps {
  /** The workspace that the page on screen belongs to. */
  asked?: string;
  /** The page cannot be shown without a workspace. */
  required?: boolean;
  /** Leave out where no page is made. */
  bar?: boolean;
  /** The page of Docs on screen. A new one goes under it. */
  page?: string;
  children: ReactNode | ((space: Space, spaces: Space[]) => ReactNode);
}

/**
 * Loads the workspaces and picks one: the one of the page, the one in the address,
 * the last one used, or the first.
 */
export function SpaceFrame({ asked, required = false, bar = true, page, children }: FrameProps) {
  const spaces = useSpaces();
  const inAddress = useSearch().get('workspace');
  const list = spaces.data;
  const wanted = asked ?? inAddress ?? store.get(STORED_SPACE);
  const current = list?.find((space) => space.key === wanted) ?? list?.[0];
  useShowSpace(current?.key);

  const content = (space: Space | undefined) =>
    typeof children === 'function' ? (space ? children(space, list!) : null) : children;

  const framed = (
    <>
      {bar && current && <Bar current={current} parent={page} />}
      {/* The same elements before and after the workspaces arrive, so that the page is not made again. */}
      <div className="dc-content pl-stack" key={required ? current?.key : undefined}>
        {content(current)}
      </div>
    </>
  );
  if (!required) return framed;
  return <Loaded data={spaces}>{() => framed}</Loaded>;
}
