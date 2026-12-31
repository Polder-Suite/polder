/** The bar above every page: which space, search, and the button to make a page. */
import { useEffect, useState, type FormEvent, type ReactNode } from 'react';
import {
  Button,
  Dialog,
  EmptyState,
  LinkButton,
  Loaded,
  navigate,
  PageHeader,
  Select,
  TextField,
  usePath,
  useSearch,
  useSession,
} from '@polder/ui';
import { SpaceForm } from './components/SpaceForm';
import { Tree } from './components/Tree';
import { store, useSpaces, useTree, type Space } from './data';

const STORED = 'polder-docs.space';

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

function Bar({ spaces, current, parent, onMade }: {
  spaces: Space[];
  current: Space;
  /** A new page goes under this one. */
  parent?: string;
  onMade: (key: string) => void;
}) {
  const { can } = useSession();
  const path = usePath();
  const [making, setMaking] = useState(false);

  function choose(key: string) {
    store.set(STORED, key);
    // A page belongs to its space, so from there you go to the overview.
    const keeps = ['/settings', '/archived', '/suggestions', '/search', '/runbooks'].includes(path);
    navigate(`${keeps ? path : '/'}?space=${encodeURIComponent(key)}`);
  }

  const query = new URLSearchParams({ space: current.key, ...(parent ? { parent } : {}) });
  return (
    <div className="dc-bar">
      <div className="dc-bar__space">
        <Select
          label="Space"
          value={current.key}
          onChange={(event) => choose(event.target.value)}
          options={spaces.map((space) => ({ value: space.key, label: space.name }))}
        />
      </div>
      {can('spaces:write') && (
        <Button variant="quiet" onClick={() => setMaking(true)}>
          New space
        </Button>
      )}
      {path !== '/search' && can('pages:read') && <SearchField space={current.key} />}
      {can('pages:write') && path !== '/new' && (
        <LinkButton icon="plus" href={`/new?${query}`} className="dc-bar__create">
          New page
        </LinkButton>
      )}
      <Dialog open={making} title="New space" onClose={() => setMaking(false)}>
        <SpaceForm
          spaces={spaces}
          onCancel={() => setMaking(false)}
          onSaved={(key) => {
            setMaking(false);
            onMade(key);
          }}
        />
      </Dialog>
    </div>
  );
}

interface FrameProps {
  /** The space that the page on screen belongs to. */
  asked?: string;
  /** The page cannot be shown without a space. */
  required?: boolean;
  /** Shows the tree next to the content, with this page marked. */
  tree?: { current?: string };
  children: ReactNode | ((space: Space, spaces: Space[]) => ReactNode);
}

/**
 * Loads the spaces and picks one: the one of the page, the one in the address,
 * the last one used, or the first.
 */
export function SpaceFrame({ asked, required = false, tree, children }: FrameProps) {
  const { can } = useSession();
  const spaces = useSpaces();
  const inAddress = useSearch().get('space');
  const list = spaces.data;
  const wanted = asked ?? inAddress ?? store.get(STORED);
  const current = list?.find((space) => space.key === wanted) ?? list?.[0];
  const pages = useTree(tree ? current?.key : undefined);
  // The trees of the app change together with the pages.
  const path = usePath();
  useEffect(() => void pages.refetch(), [path]);

  useEffect(() => {
    if (current) store.set(STORED, current.key);
  }, [current?.key]);

  async function made(key: string) {
    store.set(STORED, key);
    await spaces.refetch();
    // A new space is empty, so writing its first page comes next.
    navigate(`${can('pages:write') ? '/new' : '/'}?space=${encodeURIComponent(key)}`);
  }

  const content = (space: Space | undefined) =>
    typeof children === 'function' ? (space ? children(space, list!) : null) : children;

  if (!can('spaces:read')) {
    if (required) {
      return <EmptyState title="You cannot see spaces">Ask someone who manages accounts for access.</EmptyState>;
    }
    return <>{content(undefined)}</>;
  }

  const bar = current && (
    <Bar spaces={list!} current={current} parent={tree?.current} onMade={(key) => void made(key)} />
  );
  const body = (
    <div className="dc-content pl-stack" key={required ? current?.key : undefined}>
      {content(current)}
    </div>
  );
  const framed = (
    <>
      {bar}
      {/* The same elements before and after the spaces arrive, so that the page is not made again. */}
      {tree ? (
        <div className="dc-split">
          <div className="dc-split__tree">
            {current && (
              <Tree key={current.key} space={current.key} name={current.name} current={tree.current} tree={pages} />
            )}
          </div>
          {body}
        </div>
      ) : (
        body
      )}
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
