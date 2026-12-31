/** The pages of a workspace. Arrow keys move through it, right and left open and close. */
import { useEffect, useRef, useState, type KeyboardEvent } from 'react';
import { Icon, Link, type Data } from '@polder/ui';
import { pageHref, store, type TreeNode } from '../data';

/** The pages from the top down to this one, or nothing. */
export function pathTo(nodes: TreeNode[], id: string): TreeNode[] | null {
  for (const node of nodes) {
    if (node.id === id) return [node];
    const under = pathTo(node.children, id);
    if (under) return [node, ...under];
  }
  return null;
}

/** Every page with how deep it is, without `skip` and what is under it. */
export function flatten(nodes: TreeNode[], skip?: string, depth = 0): { node: TreeNode; depth: number }[] {
  return nodes
    .filter((node) => node.id !== skip)
    .flatMap((node) => [{ node, depth }, ...flatten(node.children, skip, depth + 1)]);
}

const storedKey = (space: string) => `polder-docs.closed.${space}`;

function readClosed(space: string): string[] {
  try {
    const found: unknown = JSON.parse(store.get(storedKey(space)) ?? '[]');
    return Array.isArray(found) ? found.filter((one) => typeof one === 'string') : [];
  } catch {
    return [];
  }
}

interface Props {
  space: string;
  name: string;
  current?: string;
  tree: Data<{ items: TreeNode[] }>;
}

export function Tree({ space, name, current, tree }: Props) {
  const [closed, setClosed] = useState(() => readClosed(space));
  const list = useRef<HTMLDivElement>(null);
  const items = tree.data?.items;

  // The page that is open is never hidden in a closed branch.
  const above = items && current ? pathTo(items, current)?.slice(0, -1).map((node) => node.id) : undefined;
  const aboveKey = above?.join(' ');
  useEffect(() => {
    if (aboveKey) setClosed((old) => old.filter((id) => !aboveKey.split(' ').includes(id)));
  }, [aboveKey]);

  function set(id: string, open: boolean) {
    setClosed((old) => {
      const next = open ? old.filter((one) => one !== id) : [...old.filter((one) => one !== id), id];
      store.set(storedKey(space), JSON.stringify(next));
      return next;
    });
  }

  function onKeyDown(event: KeyboardEvent) {
    const link = (event.target as HTMLElement).closest<HTMLAnchorElement>('a[data-page]');
    if (!link || !list.current) return;
    const links = [...list.current.querySelectorAll<HTMLAnchorElement>('a[data-page]')];
    const at = links.indexOf(link);
    const id = link.dataset.page!;
    const branch = link.dataset.branch === 'true';
    const isClosed = closed.includes(id);
    let next: HTMLAnchorElement | undefined | null;
    if (event.key === 'ArrowDown') next = links[at + 1];
    else if (event.key === 'ArrowUp') next = links[at - 1];
    else if (event.key === 'Home') next = links[0];
    else if (event.key === 'End') next = links[links.length - 1];
    else if (event.key === 'ArrowRight' && branch) {
      if (isClosed) set(id, true);
      else next = links[at + 1];
    } else if (event.key === 'ArrowLeft') {
      if (branch && !isClosed) set(id, false);
      else next = link.closest('ul')?.closest('li')?.querySelector<HTMLAnchorElement>('a[data-page]');
    } else return;
    event.preventDefault();
    next?.focus();
  }

  function branch(nodes: TreeNode[]) {
    return (
      <ul>
        {nodes.map((node) => {
          const has = node.children.length > 0;
          const open = has && !closed.includes(node.id);
          return (
            <li key={node.id}>
              <div className="dc-tree__row">
                {has ? (
                  <button
                    type="button"
                    className={open ? 'dc-tree__toggle dc-tree__toggle--open' : 'dc-tree__toggle'}
                    aria-expanded={open}
                    aria-label={`Pages under ${node.title}`}
                    onClick={() => set(node.id, !open)}
                  >
                    <Icon name="chevron" size={16} />
                  </button>
                ) : (
                  <span className="dc-tree__toggle" aria-hidden="true" />
                )}
                <Link
                  href={pageHref(node.id)}
                  data-page={node.id}
                  data-branch={has}
                  aria-current={node.id === current ? 'page' : undefined}
                >
                  {node.title}
                </Link>
              </div>
              {open && branch(node.children)}
            </li>
          );
        })}
      </ul>
    );
  }

  // While the pages load, or when they cannot, the menu just does without them.
  return (
    <nav className="dc-tree" aria-label={`Pages in ${name}`}>
      <div ref={list} onKeyDown={onKeyDown}>
        {items && (items.length === 0 ? <p className="dc-tree__none">No pages yet.</p> : branch(items))}
      </div>
      <Link href={`/archived?workspace=${encodeURIComponent(space)}`} className="dc-tree__archived">
        Archived pages
      </Link>
    </nav>
  );
}
