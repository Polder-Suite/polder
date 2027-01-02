import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { Reply } from '@polder/ui/testing';
import type { TreeNode } from '../data';
import { mockDocs, page, writes } from '../testing';
import { applyMove, placeOf, spotAt } from './drop';
import { Tree } from './Tree';

const node = (id: string, children: TreeNode[] = []): TreeNode => ({
  id,
  title: id.toUpperCase(),
  emoji: null,
  kind: 'page',
  link: `/pages/${id}`,
  workspace: 'payments',
  collection: 'col_1',
  children,
});
// a, with b and c under it, and then d.
const items = [node('a', [node('b'), node('c')]), node('d')];
const shape = (nodes: TreeNode[]): string => nodes.map((one) => one.id + (one.children.length ? `(${shape(one.children)})` : '')).join(' ');

/** Rows of 40 high, from the top. A branch is 20 to the right. */
const rows = (...ids: string[]) =>
  ids.map((id, index) => ({ id, top: index * 40, bottom: index * 40 + 40, left: 'bc'.includes(id) ? 20 : 0 }));
const all = rows('a', 'b', 'c', 'd');

describe('where a dragged page goes', () => {
  const drop = (dragged: string, x: number, y: number) => {
    const spot = spotAt(items, all, dragged, x, y);
    const place = spot && placeOf(items, dragged, spot);
    return place && shape(applyMove(items, dragged, place));
  };

  it('goes before, under or after the page below the mouse', () => {
    expect(drop('d', 50, 2)).toBe('d a(b c)');
    expect(drop('d', 50, 20)).toBe('a(b c d)');
    expect(drop('d', 50, 60)).toBe('a(b(d) c)');
    expect(drop('d', 50, 78)).toBe('a(b d c)');
    expect(drop('c', 50, 42)).toBe('a(c b) d');
    expect(drop('a', 50, 140)).toBe('d(a(b c))');
  });

  it('goes to the top of an open branch below its first line', () => {
    expect(drop('d', 50, 38)).toBe('a(d b c)');
  });

  it('leaves the branch further to the left, and below everything', () => {
    expect(drop('b', 50, 118)).toBe('a(c b) d');
    expect(drop('b', 5, 118)).toBe('a(c) b d');
    expect(drop('b', 50, 300)).toBe('a(c) d b');
  });

  it('does not go under itself, and does nothing where it already is', () => {
    expect(drop('a', 50, 60)).toBeNull();
    expect(drop('a', 50, 20)).toBeNull();
    expect(drop('c', 50, 78)).toBeNull();
    expect(drop('d', 50, 300)).toBeNull();
    expect(applyMove(items, 'a', { parent: 'b', position: 0 })).toBe(items);
  });
});

describe('dragging in the tree', () => {
  beforeEach(() => {
    vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
      const shown = [...document.querySelectorAll('[data-row]')];
      const at = shown.indexOf(this);
      return at === -1 ? new DOMRect(0, 0, 200, 1000) : new DOMRect(0, at * 40, 200, 40);
    });
    return () => vi.restoreAllMocks();
  });

  const pointer = (type: string, target: Element | Window, clientX: number, clientY: number, pointerType = 'mouse') => {
    const event = new MouseEvent(type, { bubbles: true, cancelable: true, button: 0, clientX, clientY });
    Object.defineProperty(event, 'pointerType', { value: pointerType });
    fireEvent(target, event);
  };
  const order = () => within(screen.getByRole('navigation')).getAllByRole('link').map((one) => one.textContent).filter(Boolean);

  function show(answer: Reply | (() => Reply), canWrite = true) {
    const calls = mockDocs({ 'PATCH /v1/pages/d': answer });
    const reload = vi.fn(() => Promise.resolve());
    render(<Tree workspace="col_1" label="Pages" items={items} canWrite={canWrite} reload={reload} />);
    return { calls, reload };
  }
  function dragToTop(pointerType?: string) {
    pointer('pointerdown', screen.getByRole('link', { name: 'D' }), 50, 140, pointerType);
    pointer('pointermove', window, 50, 2, pointerType);
  }

  it('shows the page in its new place at once and sends the move', async () => {
    const { calls, reload } = show({ body: page({ id: 'd' }) });
    dragToTop();
    expect(document.querySelector('.dc-tree__drop-before a')?.textContent).toBe('A');
    pointer('pointerup', window, 50, 2);
    expect(order()).toEqual(['D', 'A', 'B', 'C']);
    await waitFor(() => expect(reload).toHaveBeenCalled());
    expect(writes(calls)).toHaveLength(1);
    expect(writes(calls)[0]!.body).toEqual({ parent: null, position: 0 });
  });

  it('puts the page back and says why when it is refused', async () => {
    show({ status: 422, body: { code: 'too_deep', title: 'That is too deep', fix: 'Choose another' } });
    dragToTop();
    pointer('pointerup', window, 50, 2);
    expect((await screen.findByRole('alert')).textContent).toContain('“D” was not moved. That is too deep');
    await waitFor(() => expect(order()).toEqual(['A', 'B', 'C', 'D']));
  });

  it('does nothing after Escape or by touch', () => {
    const { calls } = show({ body: page() });
    dragToTop();
    fireEvent.keyDown(window, { key: 'Escape' });
    pointer('pointerup', window, 50, 2);
    dragToTop('touch');
    pointer('pointerup', window, 50, 2, 'touch');
    expect(order()).toEqual(['A', 'B', 'C', 'D']);
    expect(writes(calls)).toHaveLength(0);
  });

  it('has no plus and no dragging for someone who cannot write', () => {
    const { calls } = show({ body: page() }, false);
    expect(screen.queryByRole('link', { name: /New page/ })).toBeNull();
    dragToTop();
    pointer('pointerup', window, 50, 2);
    expect(order()).toEqual(['A', 'B', 'C', 'D']);
    expect(writes(calls)).toHaveLength(0);
  });
});
