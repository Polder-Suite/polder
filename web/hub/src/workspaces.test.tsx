import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { choose, mockApi, TEST_SESSION, WithSession, type Call, type Reply } from '@polder/ui/testing';
import { describe, expect, it } from 'vitest';
import { WorkspacePage } from './pages/WorkspacePage';
import { WorkspacesPage } from './pages/WorkspacesPage';

const list = (...items: unknown[]): Reply => ({ body: { items, next_cursor: null } });
const GENERAL = { key: 'general', name: 'General', archived: false, private: false, can_change: true };
const SHOP = { key: 'shop', name: 'Web shop', archived: false, private: true, can_change: true };
const OLD = { key: 'old', name: 'Old shop', archived: true, private: false, can_change: true };
const NOOR = { key: 'noor', name: 'Noor Bakker', role: 'admin' };
const EVA = { key: 'eva', name: 'Eva Smit', role: 'member' };

const ORGANISATION_ADMIN = ['accounts:write', 'people:read'];
const show = (page: 'list' | string, permissions = ORGANISATION_ADMIN) =>
  render(
    <WithSession session={{ ...TEST_SESSION, permissions, person: { key: 'noor', name: 'Noor Bakker' } }}>
      {page === 'list' ? <WorkspacesPage /> : <WorkspacePage workspaceKey={page} />}
    </WithSession>,
  );
const section = (name: string) => within(screen.getByRole('region', { name }));
const members = (can_manage: boolean, items: unknown[] = [NOOR, EVA], others: unknown[] = []): Reply => ({
  body: { items, next_cursor: null, can_manage, others },
});
const writes = (calls: Call[]) => calls.filter((call) => call.method !== 'GET');

describe('Workspaces in Hub', () => {
  it('lists them with a lock on a private one, and restores an archived one', async () => {
    const user = userEvent.setup();
    let old = OLD;
    mockApi({
      'GET /v1/workspaces': () => list(GENERAL, SHOP, old),
      'POST /v1/workspaces/old/restore': () => {
        old = { ...OLD, archived: false };
        return { body: old };
      },
    });
    show('list');
    await screen.findByRole('heading', { name: 'Archived' });
    within(screen.getByRole('row', { name: /Web shop/ })).getByRole('img', { name: 'Private' });
    expect(within(screen.getByRole('row', { name: /General/ })).queryByRole('img')).toBeNull();
    section('Archived').getByRole('rowheader', { name: 'Old shop' });
    await user.click(screen.getByRole('button', { name: 'Restore Old shop' }));
    await screen.findByText('Old shop is restored.');
    expect(screen.queryByRole('heading', { name: 'Archived' })).toBeNull();
  });

  it('makes a private one, and does not take a key that exists', async () => {
    const user = userEvent.setup();
    const calls = mockApi({
      'GET /v1/workspaces': list(GENERAL),
      'PUT /v1/workspaces/web-shop': { body: SHOP },
    });
    show('list');
    await user.click(await screen.findByRole('button', { name: 'New workspace' }));
    await user.type(screen.getByLabelText('Name'), 'General');
    await user.click(screen.getByRole('button', { name: 'Make workspace' }));
    await screen.findByText('A workspace already has this key. Choose another one.');
    expect(writes(calls)).toHaveLength(0);
    await user.clear(screen.getByLabelText('Name'));
    await user.type(screen.getByLabelText('Name'), 'Web shop');
    screen.getByText('Only its members and organisation admins see that it exists.');
    await user.click(screen.getByLabelText('Private'));
    await user.click(screen.getByRole('button', { name: 'Make workspace' }));
    await waitFor(() => expect(window.location.pathname).toBe('/workspaces/web-shop'));
    expect(writes(calls)[0]!.body).toEqual({ name: 'Web shop', private: true });
  });

  it('refuses to archive the only open one', async () => {
    const user = userEvent.setup();
    mockApi({
      'GET /v1/workspaces': list(GENERAL),
      'POST /v1/workspaces/general/archive': {
        status: 409,
        body: { code: 'last_workspace', title: 'Only one', fix: 'Make another' },
      },
    });
    show('list');
    await user.click(await screen.findByRole('button', { name: 'Archive General' }));
    await screen.findByText('This is the only workspace that is not archived.');
  });

  it('offers a member nothing that they cannot use', async () => {
    mockApi({
      'GET /v1/workspaces': list(GENERAL, SHOP),
      'GET /v1/workspaces/shop/members': members(false),
    });
    show('list', ['products:use']);
    await screen.findByRole('link', { name: 'Web shop' });
    expect(screen.queryByRole('button')).toBeNull();
  });

  it('shows the members to a member without buttons', async () => {
    mockApi({ 'GET /v1/workspaces': list(SHOP), 'GET /v1/workspaces/shop/members': members(false) });
    show('shop', ['products:use']);
    await screen.findByRole('row', { name: /Eva Smit Member/ });
    screen.getByText(/Private. Only its members and organisation admins see that it exists./);
    screen.getByText('Only an admin of this workspace or of the organisation can change it.');
    expect(screen.queryByRole('button')).toBeNull();
    expect(screen.queryByLabelText('Private')).toBeNull();
  });

  it('lets an admin of the workspace rename it, open it and manage members', async () => {
    const user = userEvent.setup();
    let others = [{ key: 'tom', name: 'Tom Vos' }];
    const calls = mockApi({
      'GET /v1/workspaces': list(SHOP),
      'GET /v1/workspaces/shop/members': () => members(true, [NOOR, EVA], others),
      'PUT /v1/workspaces/shop': { body: SHOP },
      'PUT /v1/workspaces/shop/members/tom': () => {
        others = [];
        return { status: 204 };
      },
      'PUT /v1/workspaces/shop/members/eva': { status: 204 },
      'DELETE /v1/workspaces/shop/members/eva': { status: 204 },
    });
    show('shop', ['products:use']);
    await user.click(await screen.findByLabelText('Private'));
    await user.click(screen.getByRole('button', { name: 'Save' }));
    await screen.findByText('Saved.');
    await user.click(screen.getByRole('button', { name: 'Make admin Eva Smit' }));
    await screen.findByText('Eva Smit is now an admin.');
    await user.click(screen.getByRole('button', { name: 'Remove Eva Smit' }));
    await screen.findByText('Eva Smit is removed.');
    await choose(user, screen.getByLabelText('Add someone of the organisation'), 'tom');
    await user.click(screen.getByRole('button', { name: 'Add member' }));
    await screen.findByText('Tom Vos is added.');
    screen.getByText('Everybody in the organisation is a member.');
    expect(writes(calls).map((call) => [call.method, call.path, call.body])).toEqual([
      ['PUT', '/v1/workspaces/shop', { name: 'Web shop', private: false }],
      ['PUT', '/v1/workspaces/shop/members/eva', { role: 'admin' }],
      ['DELETE', '/v1/workspaces/shop/members/eva', undefined],
      ['PUT', '/v1/workspaces/shop/members/tom', { role: 'member' }],
    ]);
  });

  it('warns before you leave a private workspace or give up being its admin', async () => {
    const user = userEvent.setup();
    const calls = mockApi({
      'GET /v1/workspaces': list(SHOP),
      'GET /v1/workspaces/shop/members': members(true),
      'DELETE /v1/workspaces/shop/members/noor': { status: 204 },
    });
    window.history.replaceState(null, '', '/workspaces/shop');
    show('shop', ['products:use']);
    await user.click(await screen.findByRole('button', { name: 'Make member Noor Bakker' }));
    screen.getByText('You stay a member, but you cannot manage Web shop anymore.');
    await user.click(screen.getByRole('button', { name: 'Cancel' }));
    await user.click(screen.getByRole('button', { name: 'Remove Noor Bakker' }));
    screen.getByText(/Web shop is private, so you will not see it anymore/);
    expect(writes(calls)).toHaveLength(0);
    await user.click(screen.getByRole('button', { name: 'Remove me' }));
    await waitFor(() => expect(window.location.pathname).toBe('/workspaces'));
  });

  it('gives an organisation admin the same, and says that they keep seeing it', async () => {
    const user = userEvent.setup();
    mockApi({ 'GET /v1/workspaces': list(SHOP), 'GET /v1/workspaces/shop/members': members(true) });
    show('shop');
    await user.click(await screen.findByRole('button', { name: 'Remove Noor Bakker' }));
    screen.getByText(/As an admin of the organisation you still see and manage it./);
  });

  it('answers for one that cannot be seen like for one that does not exist', async () => {
    mockApi({
      'GET /v1/workspaces': list(GENERAL),
      'GET /v1/workspaces/secret/members': {
        status: 404,
        body: { code: 'not_found', title: 'There is no workspace "secret"', fix: 'Look up the keys' },
      },
    });
    show('secret', ['products:use']);
    await screen.findByText('There is no such workspace');
  });
});
