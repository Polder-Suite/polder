import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { mockApi, TEST_SESSION, WithSession, type Reply } from '@polder/ui/testing';
import { describe, expect, it } from 'vitest';
import { WorkspacesPage } from './pages/WorkspacesPage';

const list = (...items: unknown[]): Reply => ({ body: { items, next_cursor: null } });
const GENERAL = { key: 'general', name: 'General', archived: false };
const OLD = { key: 'old', name: 'Old shop', archived: true };

const show = (permissions = ['accounts:write']) =>
  render(
    <WithSession session={{ ...TEST_SESSION, permissions }}>
      <WorkspacesPage />
    </WithSession>,
  );
const section = (name: string) => within(screen.getByRole('region', { name }));

describe('Workspaces in Hub', () => {
  it('lists them with the archived ones apart, and restores one', async () => {
    const user = userEvent.setup();
    let old = OLD;
    const calls = mockApi({
      'GET /v1/workspaces': () => list(GENERAL, old),
      'POST /v1/workspaces/old/restore': () => {
        old = { ...OLD, archived: false };
        return { body: old };
      },
    });
    show();
    await screen.findByRole('heading', { name: 'Archived' });
    section('Archived').getByRole('rowheader', { name: 'Old shop' });
    expect(section('Archived').queryByRole('rowheader', { name: 'General' })).toBeNull();
    await user.click(screen.getByRole('button', { name: 'Restore Old shop' }));
    await screen.findByText('Old shop is restored.');
    expect(screen.queryByRole('heading', { name: 'Archived' })).toBeNull();
    expect(calls.some((call) => call.method === 'POST')).toBe(true);
  });

  it('makes one with a suggested key, and does not take a key that exists', async () => {
    const user = userEvent.setup();
    const calls = mockApi({
      'GET /v1/workspaces': list(GENERAL),
      'PUT /v1/workspaces/web-shop': { body: {} },
    });
    show();
    await user.click(screen.getByRole('button', { name: 'New workspace' }));
    const dialog = within(screen.getByRole('dialog'));
    const key = dialog.getByLabelText<HTMLInputElement>('Key');
    await user.type(dialog.getByLabelText('Name'), 'General');
    expect(key.value).toBe('general');
    await user.click(dialog.getByRole('button', { name: 'Make workspace' }));
    await dialog.findByText('A workspace already has this key. Choose another one.');
    expect(calls.some((call) => call.method === 'PUT')).toBe(false);

    await user.clear(dialog.getByLabelText('Name'));
    await user.type(dialog.getByLabelText('Name'), 'Web shop');
    expect(key.value).toBe('web-shop');
    await user.click(dialog.getByRole('button', { name: 'Make workspace' }));
    await screen.findByText('Web shop is saved.');
    expect(calls.find((call) => call.method === 'PUT')!.body).toEqual({ name: 'Web shop' });
  });

  it('renames one without changing its key', async () => {
    const user = userEvent.setup();
    const calls = mockApi({
      'GET /v1/workspaces': list(GENERAL),
      'PUT /v1/workspaces/general': { body: {} },
    });
    show();
    await user.click(await screen.findByRole('button', { name: 'Rename General' }));
    const dialog = within(screen.getByRole('dialog'));
    expect(dialog.getByLabelText<HTMLInputElement>('Key').readOnly).toBe(true);
    await user.clear(dialog.getByLabelText('Name'));
    await user.type(dialog.getByLabelText('Name'), 'Shared');
    await user.click(dialog.getByRole('button', { name: 'Save' }));
    await screen.findByText('Shared is saved.');
    expect(calls.find((call) => call.method === 'PUT')!.body).toEqual({ name: 'Shared' });
  });

  it('says why the last one cannot be archived', async () => {
    const user = userEvent.setup();
    mockApi({
      'GET /v1/workspaces': list(GENERAL),
      'POST /v1/workspaces/general/archive': { status: 409, body: { code: 'last_workspace', title: 'x', fix: 'y' } },
    });
    show();
    await user.click(await screen.findByRole('button', { name: 'Archive General' }));
    await screen.findByText('This is the only workspace that is not archived.');
    screen.getByRole('rowheader', { name: 'General' });
  });

  it('offers no changes without the permission', async () => {
    mockApi({ 'GET /v1/workspaces': list(GENERAL, OLD) });
    show([]);
    await screen.findByRole('rowheader', { name: 'General' });
    expect(screen.queryByRole('button')).toBeNull();
  });
});
