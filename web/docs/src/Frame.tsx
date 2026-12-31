/** Which space a page shows, with search and the button to make a page above it. */
import { useState, type FormEvent, type ReactNode } from 'react';
import {
  Button,
  Dialog,
  EmptyState,
  LinkButton,
  Loaded,
  navigate,
  PageHeader,
  TextField,
  usePath,
  useSearch,
  useSession,
} from '@polder/ui';
import { SpaceForm } from './components/SpaceForm';
import { store, STORED_SPACE, useShowSpace, useSpaces, type Space } from './data';
import { useSpaceMade } from './Menu';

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
  const query = new URLSearchParams({ space: current.key, ...(parent ? { parent } : {}) });
  return (
    <div className="dc-bar">
      {path !== '/search' && can('pages:read') && <SearchField space={current.key} />}
      {can('pages:write') && path !== '/new' && (
        <LinkButton icon="plus" href={`/new?${query}`} className="dc-bar__create">
          New page
        </LinkButton>
      )}
    </div>
  );
}

interface FrameProps {
  /** The space that the page on screen belongs to. */
  asked?: string;
  /** The page cannot be shown without a space. */
  required?: boolean;
  /** Leave out where no page is made. */
  bar?: boolean;
  /** The page of Docs on screen. A new one goes under it. */
  page?: string;
  children: ReactNode | ((space: Space, spaces: Space[]) => ReactNode);
}

/**
 * Loads the spaces and picks one: the one of the page, the one in the address,
 * the last one used, or the first.
 */
export function SpaceFrame({ asked, required = false, bar = true, page, children }: FrameProps) {
  const { can } = useSession();
  const spaces = useSpaces();
  const inAddress = useSearch().get('space');
  const list = spaces.data;
  const wanted = asked ?? inAddress ?? store.get(STORED_SPACE);
  const current = list?.find((space) => space.key === wanted) ?? list?.[0];
  const made = useSpaceMade();
  useShowSpace(current?.key);

  const content = (space: Space | undefined) =>
    typeof children === 'function' ? (space ? children(space, list!) : null) : children;

  if (!can('spaces:read')) {
    if (required) {
      return <EmptyState title="You cannot see spaces">Ask someone who manages accounts for access.</EmptyState>;
    }
    return <>{content(undefined)}</>;
  }

  const framed = (
    <>
      {bar && current && <Bar current={current} parent={page} />}
      {/* The same elements before and after the spaces arrive, so that the page is not made again. */}
      <div className="dc-content pl-stack" key={required ? current?.key : undefined}>
        {content(current)}
      </div>
    </>
  );
  if (!required) return framed;
  return <Loaded data={spaces}>{() => (current ? framed : <FirstSpace onMade={(key) => void made(key)} />)}</Loaded>;
}

function FirstSpace({ onMade }: { onMade: (key: string) => void }) {
  const allowed = useSession().can('spaces:write');
  const [open, setOpen] = useState(false);
  return (
    <>
      <PageHeader title="Start with a space">A space holds the pages and runbooks of one team or subject.</PageHeader>
      <EmptyState
        title="There are no spaces yet"
        action={
          allowed && (
            <Button size="large" onClick={() => setOpen(true)}>
              Make a space
            </Button>
          )
        }
      >
        {allowed ? 'After that you write its first page.' : 'Ask someone who can manage spaces to make one.'}
      </EmptyState>
      <Dialog open={open} title="Make a space" onClose={() => setOpen(false)}>
        <SpaceForm spaces={[]} onCancel={() => setOpen(false)} onSaved={onMade} />
      </Dialog>
    </>
  );
}
