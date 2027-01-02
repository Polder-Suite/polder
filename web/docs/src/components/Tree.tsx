/**
 * Pages under each other. Arrow keys move through it, right and left open and close.
 * Who can write drags a page to another place, and has a plus to make a page under one.
 */
import { useEffect, useRef, useState, type KeyboardEvent } from 'react';
import { Button, Icon, Link } from '@polder/ui';
import { pageHref, store, type TreeNode } from '../data';
import { placeOf } from './drop';
import { useMoves } from './useMoves';
import { useTreeDrag } from './useTreeDrag';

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

const storedKey = (workspace: string) => `polder-docs.closed.${workspace}`;

function readClosed(workspace: string): string[] {
  try {
    const found: unknown = JSON.parse(store.get(storedKey(workspace)) ?? '[]');
    return Array.isArray(found) ? found.filter((one) => typeof one === 'string') : [];
  } catch {
    return [];
  }
}

interface Props {
  workspace: string;
  /** For a screen reader. */
  label: string;
  current?: string;
  /** Not there while they load. */
  items: TreeNode[] | undefined;
  /** Whether you can make and move pages here. */
  canWrite?: boolean;
  /** Loads the pages again. */
  reload?: () => Promise<void>;
}

const nothing = () => Promise.resolve();

export function Tree({ workspace, label, current, items: loaded, canWrite = false, reload = nothing }: Props) {
  const { items, move, refused, dismiss } = useMoves(loaded, reload);
  const [closed, setClosed] = useState(() => readClosed(workspace));
  const list = useRef<HTMLDivElement>(null);

  // The page that is open is never hidden in a closed branch.
  const above = items && current ? pathTo(items, current)?.slice(0, -1).map((node) => node.id) : undefined;
  const aboveKey = above?.join(' ');
  useEffect(() => {
    if (aboveKey) setClosed((old) => old.filter((id) => !aboveKey.split(' ').includes(id)));
  }, [aboveKey]);

  function set(id: string, open: boolean) {
    setClosed((old) => {
      const next = open ? old.filter((one) => one !== id) : [...old.filter((one) => one !== id), id];
      store.set(storedKey(workspace), JSON.stringify(next));
      return next;
    });
  }

  const { dragging, start } = useTreeDrag({
    list,
    items: items ?? [],
    onDrop(id, spot) {
      const node = items && pathTo(items, id)?.at(-1);
      const place = items && placeOf(items, id, spot);
      if (!node || !place) return;
      // So that the page does not vanish into a closed branch.
      if (place.parent !== null) set(place.parent, true);
      move(node, place);
    },
  });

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

  function itemClass(id: string) {
    if (dragging?.id === id) return 'dc-tree__dragged';
    return dragging?.spot?.id === id ? `dc-tree__drop-${dragging.spot.where}` : undefined;
  }

  function branch(nodes: TreeNode[]) {
    return (
      <ul>
        {nodes.map((node) => {
          const has = node.children.length > 0;
          const open = has && !closed.includes(node.id);
          return (
            <li key={node.id} className={itemClass(node.id)}>
              <div className="dc-tree__row" data-row={node.id}>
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
                  // The browser would drag the address.
                  draggable={false}
                  onPointerDown={canWrite ? (event) => start(event, node.id) : undefined}
                  aria-current={node.id === current ? 'page' : undefined}
                >
                  {/* Inside one element, because a link in the menu puts space between them. */}
                  <span>
                    {node.emoji && (
                      <span className="dc-tree__emoji" aria-hidden="true">
                        {node.emoji}
                      </span>
                    )}
                    {node.title}
                  </span>
                </Link>
                {canWrite && (
                  <Link
                    href={`/new?parent=${encodeURIComponent(node.id)}`}
                    className="dc-tree__add"
                    aria-label={`New page under ${node.title}`}
                    title="New page under this one"
                    draggable={false}
                  >
                    <Icon name="plus" size={16} />
                  </Link>
                )}
              </div>
              {open && branch(node.children)}
            </li>
          );
        })}
      </ul>
    );
  }

  return (
    <nav className={dragging ? 'dc-tree dc-tree--dragging' : 'dc-tree'} aria-label={label}>
      {refused && (
        <div className="dc-tree__refused" role="alert">
          <p>{refused}</p>
          <Button variant="quiet" icon="close" label="Dismiss" onClick={dismiss} />
        </div>
      )}
      <div ref={list} onKeyDown={onKeyDown}>
        {items && (items.length === 0 ? <p className="dc-tree__none">No pages yet.</p> : branch(items))}
      </div>
    </nav>
  );
}
