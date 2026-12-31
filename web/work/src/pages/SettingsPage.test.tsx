import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { WithSession } from '@polder/ui/testing';
import { board, item, list, mockWork, PAY, SESSION, writes } from '../testing';
import { SettingsPage } from './SettingsPage';

const COUNTS = 'GET /v1/projects/PAY/board?limit=1';

const show = (permissions = SESSION.permissions) =>
  render(
    <WithSession session={{ ...SESSION, permissions }}>
      <SettingsPage project={PAY} />
    </WithSession>,
  );

describe('Project settings', () => {
  it('renames, adds, reorders and regroups statuses, with the ids of those that exist', async () => {
    const user = userEvent.setup();
    const calls = mockWork({
      [COUNTS]: { body: board([]) },
      'PUT /v1/projects/PAY': { body: { ...PAY, version: 2 } },
    });
    show();
    const name = await screen.findByLabelText('Name of status 2');
    await user.clear(name);
    await user.type(name, 'Building');
    await user.click(screen.getByRole('button', { name: 'Add status' }));
    await user.type(screen.getByLabelText('Name of status 4'), 'Review');
    await user.click(screen.getByRole('button', { name: 'Up Review' }));
    await user.click(screen.getByRole('button', { name: 'Save' }));
    await screen.findByText('Saved.');
    expect(writes(calls)[0]!.body).toEqual({
      name: 'Payments',
      statuses: [
        { id: 'sts_todo', name: 'To do', group: 'todo' },
        { id: 'sts_doing', name: 'Building', group: 'doing' },
        { name: 'Review', group: 'doing' },
        { id: 'sts_done', name: 'Done', group: 'done' },
      ],
    });
    expect(writes(calls)[0]!.headers['If-Match']).toBe('"1"');
  });

  it('removes an empty status, and explains why others cannot go', async () => {
    const user = userEvent.setup();
    const calls = mockWork({
      [COUNTS]: { body: board([[item(1)]]) },
      'PUT /v1/projects/PAY': {
        status: 409,
        body: { code: 'status_in_use', title: 'These statuses still have items: In progress', fix: 'x' },
      },
    });
    show();
    await screen.findByText('1 item has this status. Move them on the board first to remove it.');
    screen.getByText('The only status in the group Done, so it cannot be removed.');
    expect(screen.getByRole<HTMLButtonElement>('button', { name: 'Remove To do' }).disabled).toBe(true);
    await user.click(screen.getByRole('button', { name: 'Add status' }));
    await user.type(screen.getByLabelText('Name of status 4'), 'Review');
    await user.click(screen.getByRole('button', { name: 'Remove In progress' }));
    await user.click(screen.getByRole('button', { name: 'Save' }));
    await screen.findByText('These statuses still have items: In progress.');
    expect(writes(calls)).toHaveLength(1);
    expect(screen.getByLabelText<HTMLInputElement>('Name of status 3').value).toBe('Review');
  });

  it('lets the person choose when someone else saved first', async () => {
    const user = userEvent.setup();
    let version = 1;
    const theirs = { ...PAY, name: 'Money', version: 2 };
    const calls = mockWork({
      [COUNTS]: { body: board([]) },
      'GET /v1/projects?limit=200': () => list(version === 1 ? PAY : theirs),
      'PUT /v1/projects/PAY': (call) => {
        if (call.headers['If-Match'] === '"2"') return { body: { ...PAY, name: 'Mine', version: 3 } };
        version = 2;
        return { status: 412, body: { code: 'changed_by_someone_else', title: 'Changed', fix: 'x' } };
      },
    });
    show();
    const name = await screen.findByLabelText<HTMLInputElement>('Project name');
    await user.clear(name);
    await user.type(name, 'Mine');
    await user.click(screen.getByRole('button', { name: 'Save' }));
    await screen.findByText(/Now saved: Money/);
    expect(name.value).toBe('Mine');
    await user.click(screen.getByRole('button', { name: 'Keep mine' }));
    await user.click(screen.getByRole('button', { name: 'Save' }));
    await screen.findByText('Saved.');
    expect(writes(calls)[1]!.headers['If-Match']).toBe('"2"');
  });

  it('only shows without projects:write', async () => {
    mockWork({ [COUNTS]: { body: board([]) } });
    show(['items:read', 'projects:read']);
    expect((await screen.findByLabelText<HTMLInputElement>('Project name')).readOnly).toBe(true);
    expect(screen.queryByRole('button')).toBeNull();
  });
});
