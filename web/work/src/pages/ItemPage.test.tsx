import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { WithSession, type Reply, choose } from '@polder/ui/testing';
import { CYCLE, item, list, mockWork, SESSION, writes } from '../testing';
import { ItemPage } from './ItemPage';

const found = (body: unknown, version = 1): Reply => ({ body, headers: { ETag: `"${version}"` } });
const first = item(1, { title: 'Retry payments', description: 'Line one\n<b>Line two</b>' });
const conflict: Reply = { status: 412, body: { code: 'changed_by_someone_else', title: 'Changed', fix: 'Read again' } };

function routes(more: Parameters<typeof mockWork>[0] = {}) {
  return mockWork({
    'GET /v1/items/PAY-1': found(first),
    'GET /v1/items/PAY-1/comments?limit=200': list({
      id: 'cmt_1',
      text: 'Looks fine',
      person: 'eva',
      actor: 'agent',
      created_at: '2027-01-04T11:00:00Z',
    }),
    'GET /v1/items/PAY-1/history?limit=200': list({
      at: '2027-01-04T11:00:00Z',
      person: 'eva',
      actor: 'person',
      kind: 'moved',
      changes: { status: { from: 'To do', to: 'In progress' } },
    }),
    ...more,
  });
}

const show = (permissions = SESSION.permissions) =>
  render(
    <WithSession session={{ ...SESSION, permissions }}>
      <ItemPage itemKey="PAY-1" />
    </WithSession>,
  );

describe('Item page', () => {
  it('shows the text as it is, the comments and the history in sentences', async () => {
    routes();
    show();
    await screen.findByRole('heading', { level: 1, name: 'Retry payments' });
    screen.getByText((_, element) => element?.textContent === 'Line one\n<b>Line two</b>');
    expect(document.querySelector('b')).toBeNull();
    await screen.findByText('Eva Smit moved this from To do to In progress.');
    screen.getByText('An agent for Eva Smit');
  });

  it('keeps typed text on a 412, shows what changed and lets the person choose', async () => {
    const user = userEvent.setup();
    let version = 1;
    const theirs = { ...first, title: 'Retry card payments', description: 'Theirs', version: 2 };
    const calls = routes({
      'GET /v1/items/PAY-1': () => (version === 1 ? found(first) : found(theirs, 2)),
      'PATCH /v1/items/PAY-1': (call) => {
        if (call.headers['If-Match'] === '"2"') return found({ ...theirs, warnings: [] }, 3);
        version = 2;
        return conflict;
      },
    });
    show();
    await user.click(await screen.findByRole('button', { name: /^Edit/ }));
    const description = screen.getByRole<HTMLTextAreaElement>('textbox', { name: 'Description' });
    await user.clear(description);
    await user.type(description, 'Mine');
    await user.click(screen.getByRole('button', { name: 'Save' }));

    await screen.findByText('Someone else changed this item while you were editing.');
    expect(description.value).toBe('Mine');
    // The title was not touched, so it follows. The description has two versions.
    expect(screen.getByLabelText<HTMLInputElement>('Title').value).toBe('Retry card payments');
    screen.getByText('Someone else changed the description.');
    screen.getByText('Theirs', { selector: 'blockquote' });
    expect(screen.getByRole<HTMLButtonElement>('button', { name: 'Save' }).disabled).toBe(true);

    await user.click(screen.getByRole('button', { name: 'Keep mine for the description' }));
    await user.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(writes(calls)).toHaveLength(2));
    expect(writes(calls)[1]!.body).toEqual({ description: 'Mine' });
    expect(writes(calls)[1]!.headers['If-Match']).toBe('"2"');
  });

  it('saves a field when it is chosen, and the status with a move', async () => {
    const user = userEvent.setup();
    const calls = routes({
      'PATCH /v1/items/PAY-1': found({ ...first, warnings: [] }),
      'POST /v1/items/PAY-1/move': found(first),
    });
    show();
    await waitFor(() => expect(screen.getByLabelText('Status').textContent).toBe('To do'));
    await choose(user, screen.getByLabelText('Status'), 'In progress');
    await choose(user, screen.getByLabelText('Priority'), 'high');
    await choose(user, screen.getByLabelText('Cycle'), '');
    await waitFor(() => expect(writes(calls)).toHaveLength(3));
    expect(writes(calls).map((call) => [call.method, call.body])).toEqual([
      ['POST', { status: 'sts_doing' }],
      ['PATCH', { priority: 'high' }],
      ['PATCH', { cycle: null }],
    ]);
    expect(writes(calls)[0]!.headers['If-Match']).toBe('"1"');
    expect(screen.getByLabelText('Cycle').textContent).toBe(CYCLE.name);
  });

  it('keeps a comment that could not be added', async () => {
    const user = userEvent.setup();
    routes({ 'POST /v1/items/PAY-1/comments': { status: 503, body: { title: 'Not ready', fix: 'Try again' } } });
    show();
    const field = await screen.findByLabelText<HTMLTextAreaElement>('Add a comment');
    await user.type(field, 'Still here');
    await user.click(screen.getByRole('button', { name: 'Comment' }));
    await screen.findByRole('alert');
    expect(field.value).toBe('Still here');
  });

  it('deletes only after a confirmation', async () => {
    const user = userEvent.setup();
    const calls = routes({ 'DELETE /v1/items/PAY-1': { status: 204 } });
    show();
    await user.click(await screen.findByRole('button', { name: 'Delete item' }));
    expect(writes(calls)).toHaveLength(0);
    const dialog = screen.getByRole('dialog', { name: 'Delete PAY-1?' });
    await user.click(within(dialog).getByRole('button', { name: 'Delete' }));
    await waitFor(() => expect(writes(calls)[0]!.method).toBe('DELETE'));
    expect(writes(calls)[0]!.headers['If-Match']).toBe('"1"');
  });

  it('only reads without items:write', async () => {
    routes();
    show(['items:read', 'projects:read', 'people:read']);
    await screen.findByRole('heading', { level: 1, name: 'Retry payments' });
    expect(screen.queryByRole('button')).toBeNull();
    expect(screen.getByLabelText<HTMLButtonElement>('Priority').disabled).toBe(true);
  });
});
