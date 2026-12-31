/** The board as data: what a move changes, and what the filters show. No screen and no calls. */
import type { Group, Item, ItemType, Priority } from './data';

export type Card = Omit<Item, 'description'>;

export interface Column {
  id: string;
  name: string;
  group: Group;
  total: number;
  more: boolean;
  items: Card[];
}

export interface Board {
  project: { key: string; name: string; version: number };
  cycle: string | null;
  columns: Column[];
}

/** The body of a move: a status and at most one place. */
export interface Target {
  status: string;
  after?: string;
  before?: string;
  position?: 'first' | 'last';
}

/** Where to go to be at `index` among `others`, the cards of the column without the moved one. */
export function targetAt(status: string, others: { key: string }[], index: number): Target {
  if (others.length === 0) return { status, position: 'last' };
  if (index <= 0) return { status, before: others[0]!.key };
  return { status, after: others[Math.min(index, others.length) - 1]!.key };
}

export function findCard(board: Board, key: string): { column: Column; index: number; card: Card } | undefined {
  for (const column of board.columns) {
    const index = column.items.findIndex((card) => card.key === key);
    if (index >= 0) return { column, index, card: column.items[index]! };
  }
  return undefined;
}

/** The board as it will be after the move. Unchanged when the card or the status is not on it. */
export function applyMove(board: Board, key: string, to: Target, version?: number): Board {
  const found = findCard(board, key);
  const column = board.columns.find((other) => other.id === to.status);
  if (!found || !column) return board;
  const card: Card = {
    ...found.card,
    status: column.name,
    status_id: column.id,
    status_group: column.group,
    version: Math.max(version ?? 0, found.card.version),
  };
  const others = column.items.filter((other) => other.key !== key);
  const anchor = others.findIndex((other) => other.key === (to.after ?? to.before));
  let index = others.length;
  if (anchor >= 0) index = to.after ? anchor + 1 : anchor;
  else if (to.position === 'first') index = 0;
  const items = [...others.slice(0, index), card, ...others.slice(index)];
  return {
    ...board,
    columns: board.columns.map((other) => {
      if (other.id === column.id) {
        const total = other.total + (found.column.id === column.id ? 0 : 1);
        return { ...other, items, total };
      }
      if (other.id === found.column.id) {
        return { ...other, items: other.items.filter((one) => one.key !== key), total: other.total - 1 };
      }
      return other;
    }),
  };
}

export interface Filters {
  /** A person key, `none`, or empty for everyone. */
  assignee: string;
  type: ItemType | '';
  priority: Priority | '';
  text: string;
}

export const isFiltering = (filters: Filters) =>
  Boolean(filters.assignee || filters.type || filters.priority || filters.text.trim());

export function matches(card: Card, filters: Filters): boolean {
  const text = filters.text.trim().toLowerCase();
  return (
    (!filters.assignee || (card.assignee ?? 'none') === filters.assignee) &&
    (!filters.type || card.type === filters.type) &&
    (!filters.priority || card.priority === filters.priority) &&
    (!text || card.title.toLowerCase().includes(text) || card.key.toLowerCase().includes(text))
  );
}
