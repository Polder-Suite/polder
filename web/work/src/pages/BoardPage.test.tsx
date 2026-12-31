import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { WithSession, type Reply } from '@polder/ui/testing';
import { board, BOARD, item, list, mockWork, PAY, SESSION, writes } from '../testing';
import { BoardPage, POLL_MS } from './BoardPage';

const start = () => board([[item(1), item(2), item(3, { assignee: 'eva' })], [item(4)]]);
const moved = (number: number, version = 2): Reply => ({ body: item(number, { version }) });

const show = (permissions = SESSION.permissions) =>
  render(
    <WithSession session={{ ...SESSION, permissions }}>
      <BoardPage project={PAY} />
    </WithSession>,
  );

const column = (name: string) => screen.getByRole('region', { name: new RegExp(`^${name}`) });
const cards = (name: string) =>
  within(column(name))
    .queryAllByRole('link')
    .map((link) => link.textContent);

/** jsdom has no layout, so the columns get a place: 300 wide, cards 100 high. */
function layout() {
  vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
    const rect = (left: number, top: number, width: number, height: number) =>
      ({ left, top, width, height, right: left + width, bottom: top + height }) as DOMRect;
    const columns = [...document.querySelectorAll('[data-column]')];
    const own = this.closest('[data-column]');
    const x = own ? columns.indexOf(own) * 300 : 0;
    if (this.dataset.column) return rect(x, 0, 280, 600);
    if (this.dataset.card) {
      const index = [...own!.querySelectorAll('[data-card]')].indexOf(this);
      return rect(x, 100 + index * 100, 280, 90);
    }
    return rect(0, 0, 0, 0);
  });
}

function pointer(type: string, target: Element | Window, x: number, y: number, pointerType = 'mouse') {
  const event = new MouseEvent(type, { bubbles: true, cancelable: true, clientX: x, clientY: y, button: 0 });
  Object.assign(event, { pointerId: 1, pointerType });
  act(() => void target.dispatchEvent(event));
}

const card = (key: string) => document.querySelector(`[data-card="${key}"]`)!;

beforeEach(() => vi.restoreAllMocks());

describe('Board', () => {
  it('shows the active cycle with its columns, counts and cards', async () => {
    mockWork({ [BOARD]: { body: start() } });
    show();
    await screen.findByRole('heading', { level: 1, name: 'Sprint 24' });
    await screen.findByRole('region', { name: /^To do 3/ });
    expect(cards('To do')).toEqual(['Item 1', 'Item 2', 'Item 3']);
    screen.getByRole('img', { name: 'Eva Smit' });
  });

  it('moves a card with the mouse to an exact place, at once', async () => {
    layout();
    let answer = start();
    const calls = mockWork({
      [BOARD]: () => ({ body: answer }),
      'POST /v1/items/PAY-2/move': () => {
        answer = board([[item(1), item(3)], [item(2, { version: 2 }), item(4)]]);
        return moved(2);
      },
    });
    show();
    await screen.findByRole('link', { name: 'Item 2' });

    pointer('pointerdown', card('PAY-2'), 10, 210);
    pointer('pointermove', window, 310, 120);
    pointer('pointerup', window, 310, 120);

    expect(cards('In progress')).toEqual(['Item 2', 'Item 4']);
    await waitFor(() => expect(writes(calls)).toHaveLength(1));
    const [post] = writes(calls);
    expect(post!.body).toEqual({ status: 'sts_doing', before: 'PAY-4' });
    expect(post!.headers['If-Match']).toBe('"1"');
    await waitFor(() => expect(calls.filter((call) => call.path.includes('/board'))).toHaveLength(2));
    expect(cards('In progress')).toEqual(['Item 2', 'Item 4']);
  });

  it('drags by touch only from the handle', async () => {
    layout();
    const calls = mockWork({ [BOARD]: { body: start() }, 'POST /v1/items/PAY-1/move': moved(1, 1) });
    show();
    await screen.findByRole('link', { name: 'Item 1' });

    pointer('pointerdown', card('PAY-1'), 10, 110, 'touch');
    pointer('pointermove', window, 10, 330, 'touch');
    pointer('pointerup', window, 10, 330, 'touch');
    expect(writes(calls)).toHaveLength(0);

    pointer('pointerdown', screen.getByRole('button', { name: 'Move PAY-1' }), 10, 180, 'touch');
    pointer('pointermove', window, 10, 390, 'touch');
    pointer('pointerup', window, 10, 390, 'touch');
    await waitFor(() => expect(writes(calls)).toHaveLength(1));
    expect(writes(calls)[0]!.body).toEqual({ status: 'sts_todo', after: 'PAY-3' });
  });

  it('moves a card with the keyboard through the Move dialog, and keeps the focus', async () => {
    const user = userEvent.setup();
    let answer = start();
    const calls = mockWork({
      [BOARD]: () => ({ body: answer }),
      'POST /v1/items/PAY-1/move': () => {
        answer = board([[item(2), item(3)], [item(4), item(1, { version: 2 })]]);
        return moved(1);
      },
    });
    show();
    const handle = await screen.findByRole('button', { name: 'Move PAY-1' });
    handle.focus();
    await user.keyboard('{Enter}');
    const dialog = screen.getByRole('dialog', { name: 'Move PAY-1' });
    await user.selectOptions(within(dialog).getByLabelText('Status'), 'In progress');
    await user.selectOptions(within(dialog).getByLabelText('Place'), 'PAY-4');
    within(dialog).getByRole('button', { name: 'Move' }).focus();
    await user.keyboard('{Enter}');

    await screen.findByText('Moved PAY-1 to In progress, place 2.');
    await waitFor(() => expect(writes(calls)[0]!.body).toEqual({ status: 'sts_doing', after: 'PAY-4' }));
    await waitFor(() => expect(document.activeElement?.getAttribute('data-move')).toBe('PAY-1'));
  });

  it.each([
    [409, 'not_in_that_status', 'The card next to that place has moved.'],
    [412, 'changed_by_someone_else', 'Someone else changed it just now.'],
  ])('puts a refused move back and reads the board again (%i)', async (status, code, text) => {
    layout();
    const calls = mockWork({
      [BOARD]: { body: start() },
      'POST /v1/items/PAY-2/move': { status, body: { code, title: 'No', fix: 'No' } },
    });
    show();
    await screen.findByRole('link', { name: 'Item 2' });
    pointer('pointerdown', card('PAY-2'), 10, 210);
    pointer('pointermove', window, 310, 500);
    pointer('pointerup', window, 310, 500);

    const alert = await screen.findByRole('alert');
    expect(alert.textContent).toContain('PAY-2 was not moved.');
    expect(alert.textContent).toContain(text);
    expect(cards('To do')).toEqual(['Item 1', 'Item 2', 'Item 3']);
    expect(cards('In progress')).toEqual(['Item 4']);
    await waitFor(() => expect(calls.filter((call) => call.path.includes('/board'))).toHaveLength(2));
  });

  it('keeps the board still while a card is dragged, and shows the news after', async () => {
    layout();
    vi.useFakeTimers({ shouldAdvanceTime: true });
    let answer = start();
    const calls = mockWork({
      [BOARD]: () => ({ body: answer }),
      'POST /v1/items/PAY-2/move': moved(2, 1),
    });
    show();
    await screen.findByRole('link', { name: 'Item 2' });
    pointer('pointerdown', card('PAY-2'), 10, 210);
    pointer('pointermove', window, 10, 130);

    // Meanwhile someone removes the dragged card and adds another.
    answer = board([[item(1), item(9)], [item(4)]]);
    await act(() => vi.advanceTimersByTimeAsync(POLL_MS + 100));
    expect(calls.filter((call) => call.path.includes('/board')).length).toBeGreaterThan(1);
    expect(cards('To do')).toEqual(['Item 1', 'Item 2', 'Item 3']);

    pointer('pointerup', window, 10, 130);
    await waitFor(() => expect(cards('To do')).toEqual(['Item 1', 'Item 9']));
    expect(writes(calls)[0]!.body).toEqual({ status: 'sts_todo', before: 'PAY-1' });
  });

  it('stops a drag with Escape', async () => {
    layout();
    const calls = mockWork({ [BOARD]: { body: start() } });
    show();
    await screen.findByRole('link', { name: 'Item 2' });
    pointer('pointerdown', card('PAY-2'), 10, 210);
    pointer('pointermove', window, 310, 120);
    act(() => void fireEvent.keyDown(window, { key: 'Escape' }));
    pointer('pointerup', window, 310, 120);
    expect(writes(calls)).toHaveLength(0);
    expect(cards('To do')).toEqual(['Item 1', 'Item 2', 'Item 3']);
  });

  it('filters on assignee and text, and says how many there are', async () => {
    const user = userEvent.setup();
    mockWork({ [BOARD]: { body: start() }, [`${BOARD}&limit=500`]: { body: start() } });
    show();
    await screen.findByRole('link', { name: 'Item 1' });
    await user.click(screen.getByRole('button', { name: 'Filter' }));
    await user.selectOptions(screen.getByLabelText('Assignee'), 'eva');
    expect(cards('To do')).toEqual(['Item 3']);
    screen.getByRole('region', { name: /^To do 1 of 3/ });
    await user.selectOptions(screen.getByLabelText('Assignee'), '');
    await user.type(screen.getByLabelText('Search title or key'), 'pay-2');
    expect(cards('To do')).toEqual(['Item 2']);
  });

  it('adds a card at the bottom of a column in the active cycle', async () => {
    const user = userEvent.setup();
    const calls = mockWork({
      [BOARD]: { body: start() },
      'POST /v1/items': { status: 201, body: { ...item(5), warnings: ['There is no description'] } },
    });
    show();
    await user.click(await screen.findByRole('button', { name: 'Add a card to In progress' }));
    await user.type(screen.getByLabelText('New card in In progress'), 'Retry payments{Enter}');
    await screen.findByText('Added PAY-5.');
    expect(writes(calls)[0]!.body).toEqual({
      project: 'PAY',
      title: 'Retry payments',
      status: 'sts_doing',
      cycle: 'cyc_24',
    });
  });

  it('says when a column has more cards than are shown', async () => {
    const many = start();
    many.columns[0] = { ...many.columns[0]!, total: 130, more: true };
    mockWork({ [BOARD]: { body: many } });
    show();
    await screen.findByText('Showing 3 of 130 cards.');
    screen.getByRole('button', { name: 'Show more of To do' });
  });

  it('shows the whole project when no cycle is active', async () => {
    mockWork({ 'GET /v1/projects/PAY/cycles': list(), 'GET /v1/projects/PAY/board': { body: start() } });
    show();
    await screen.findByText('No cycle is active, so this is every item.');
    await screen.findByRole('link', { name: 'Item 1' });
  });

  it('cannot change anything without items:write', async () => {
    mockWork({ [BOARD]: { body: start() } });
    show(['items:read', 'projects:read', 'people:read']);
    await screen.findByRole('link', { name: 'Item 1' });
    expect(screen.queryByRole('button', { name: /^Move|Add a card|Complete cycle/ })).toBeNull();
  });
});
