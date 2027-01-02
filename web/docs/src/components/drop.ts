/** Where a page that is dragged through the tree would go. No DOM, only the boxes of the rows. */
import type { TreeNode } from '../data';

/** A line before or after a page, or the page itself to go under it. */
export interface Spot {
  id: string;
  where: 'before' | 'after' | 'under';
}

/** Under which page, and the place from 0 among the others there. */
export interface Place {
  parent: string | null;
  position: number;
}

/** One row on screen, from top to bottom. */
export interface Row {
  id: string;
  top: number;
  bottom: number;
  left: number;
}

interface Found {
  node: TreeNode;
  parent: TreeNode | null;
  siblings: TreeNode[];
}

function find(nodes: TreeNode[], id: string, parent: TreeNode | null = null): Found | undefined {
  for (const node of nodes) {
    if (node.id === id) return { node, parent, siblings: nodes };
    const under = find(node.children, id, node);
    if (under) return under;
  }
  return undefined;
}

/** How far below the last row still is that row. Further down is the end of the top. */
const NEAR = 12;

/**
 * The upper quarter of a row is before it, the lower quarter after it and the rest under
 * it. After the last page of a branch, further to the left is after the branch.
 */
export function spotAt(items: TreeNode[], rows: Row[], dragged: string, x: number, y: number): Spot | null {
  const last = rows.at(-1);
  if (!last || y < rows[0]!.top - NEAR) return null;
  if (y > last.bottom + NEAR) {
    const end = items.filter((node) => node.id !== dragged).at(-1);
    return end ? { id: end.id, where: 'after' } : null;
  }
  // Between two rows is the lower one.
  const at = rows.findIndex((row) => y < row.bottom);
  const row = at === -1 ? last : rows[at]!;
  const moving = find(items, dragged);
  let over = find(items, row.id);
  // A page cannot go under itself.
  if (!moving || !over || find([moving.node], row.id)) return null;

  const part = (y - row.top) / (row.bottom - row.top);
  if (part < 0.25) return { id: row.id, where: 'before' };
  if (part <= 0.75) return { id: row.id, where: 'under' };

  const shown = new Map(rows.map((one) => [one.id, one]));
  // The line under an open page is above the first page in it.
  const first = over.node.children.find((node) => node.id !== dragged && shown.has(node.id));
  if (first) return { id: first.id, where: 'before' };
  while (over.parent) {
    const isLast = over.siblings.filter((node) => node.id !== dragged).at(-1) === over.node;
    const left = shown.get(over.node.id)?.left ?? 0;
    const above = find(items, over.parent.id);
    if (!isLast || x >= left || !above) break;
    over = above;
  }
  return { id: over.node.id, where: 'after' };
}

/** Nothing when the page would stay where it is, or when one of the two is gone. */
export function placeOf(items: TreeNode[], dragged: string, spot: Spot): Place | null {
  const from = find(items, dragged);
  const to = find(items, spot.id);
  if (!from || !to || find([from.node], spot.id)) return null;
  const under = spot.where === 'under';
  const parent = under ? to.node : to.parent;
  const others = (under ? to.node.children : to.siblings).filter((node) => node.id !== dragged);
  const position = under ? others.length : others.indexOf(to.node) + (spot.where === 'after' ? 1 : 0);
  if (parent?.id === from.parent?.id && from.siblings.indexOf(from.node) === position) return null;
  return { parent: parent?.id ?? null, position };
}

/** The tree after a move. The same tree when the move no longer fits. */
export function applyMove(items: TreeNode[], id: string, { parent, position }: Place): TreeNode[] {
  const moved = find(items, id)?.node;
  if (!moved || (parent !== null && (!find(items, parent) || find([moved], parent)))) return items;
  const put = (nodes: TreeNode[], under: string | null): TreeNode[] => {
    const rest = nodes.filter((node) => node.id !== id).map((node) => ({ ...node, children: put(node.children, node.id) }));
    return under === parent ? [...rest.slice(0, position), moved, ...rest.slice(position)] : rest;
  };
  return put(items, null);
}
