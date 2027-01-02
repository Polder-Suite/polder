import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { mockApi, TEST_SESSION, WithSession, type Call, type Reply, choose, pickAction, findRow } from '@polder/ui/testing';
import { HubPeoplePage } from './routes';

const MANAGER = { ...TEST_SESSION, permissions: ['products:use', 'people:read', 'people:write', 'accounts:write'] };
const person = (key: string, name: string, sign_in: string, link_expires_at: string | null = null) => ({
  id: `per_${key}`,
  key,
  name,
  email: null,
  sign_in,
  link_expires_at,
  linked: false,
});
const EXPIRES = '2027-01-08T12:00:00Z';
const LINK = { body: { secret: 'polder_abc', expires_at: EXPIRES } };

const WORKSPACE = (key: string, name: string, more: object = {}) => ({
  key,
  name,
  archived: false,
  private: false,
  can_change: true,
  ...more,
});
const list = (...items: unknown[]): Reply => ({ body: { items, next_cursor: null } });

function show(
  people: () => unknown[],
  routes: Record<string, Reply>,
  session = MANAGER,
  blocked: () => { key: string; blocked_at: string }[] = () => [],
  withoutGitHub: string[] = [],
) {
  const calls = mockApi({
    'GET /v1/people': () => ({ body: { items: people(), next_cursor: null } }),
    'GET /v1/people/blocked': () => ({ body: { items: blocked(), next_cursor: null } }),
    'GET /v1/people/unlinked': () => ({
      body: { items: withoutGitHub.map((key) => ({ key })), next_cursor: null },
    }),
    'GET /v1/people/roles': list({ key: 'noor', role: 'admin' }, { key: 'eva', role: 'member' }),
    'GET /v1/setup': { body: { provider: { kind: 'github', name: 'GitHub' } } },
    'GET /v1/workspaces': list(WORKSPACE('general', 'General'), WORKSPACE('old', 'Old', { archived: true })),
    ...routes,
  });
  render(
    <WithSession session={session}>
      <HubPeoplePage />
    </WithSession>,
  );
  return calls;
}
const sent = (calls: Call[], method = 'PUT') => calls.find((call) => call.method === method)!.body;
const invite = async (user: ReturnType<typeof userEvent.setup>) => {
  await user.click(await screen.findByRole('button', { name: 'Invite Eva Smit' }));
  return screen.findByRole('button', { name: 'Make invitation link' });
};
const TWO = list(WORKSPACE('general', 'General'), WORKSPACE('shop', 'Web shop', { private: true }));
const EVA_NEW = () => [person('eva', 'Eva Smit', 'none')];
const EVA = () => [person('noor', 'Noor Bakker', 'active'), person('eva', 'Eva Smit', 'active')];

describe('Sign-in of people in Hub', () => {
  it('shows the role of each person, and only offers changes to who may make them', async () => {
    const people = [
      person('noor', 'Noor Bakker', 'active'),
      person('eva', 'Eva Smit', 'active'),
      person('tom', 'Tom Vos', 'none'),
    ];
    show(() => people, {}, { ...MANAGER, permissions: ['products:use', 'people:read', 'people:write'] });
    expect((await findRow('Noor Bakker')).textContent).toMatch(/Admin.*Has an account/);
    expect((await findRow('Eva Smit')).textContent).toMatch(/Member.*Has an account/);
    expect((await findRow('Tom Vos')).textContent).toMatch(/No role yet.*No sign-in/);
    screen.getByText(/A member can use every product/);
    expect(screen.queryByRole('button', { name: /^Invite/ })).toBeNull();
    await userEvent.click(screen.getByRole('button', { name: 'Actions for Eva Smit' }));
    expect(screen.getAllByRole('menuitem').map((item) => item.textContent)).toEqual(['Edit']);
  });

  it('makes a link for one workspace without asking which, and shows it once', async () => {
    const user = userEvent.setup();
    const calls = show(() => [person('noor', 'Noor Bakker', 'active'), person('eva', 'Eva Smit', 'none')], {
      'PUT /v1/people/eva/sign-in-link': LINK,
    });
    const make = await invite(user);
    await waitFor(() => expect(make).toHaveProperty('disabled', false));
    expect(screen.queryByRole('checkbox')).toBeNull();
    await user.click(make);
    const link = await screen.findByLabelText<HTMLInputElement>('Link');
    expect(link.value).toBe(`${window.location.origin}/invitation#polder_abc`);
    expect(document.activeElement).toBe(link);
    expect(sent(calls)).toEqual({ role: 'member', workspaces: ['general'] });

    await user.click(screen.getByRole('button', { name: 'Copy link' }));
    await screen.findByText('Copied.');
    expect(await navigator.clipboard.readText()).toBe(link.value);
    await user.click(screen.getByRole('button', { name: 'Done' }));
    expect(screen.queryByDisplayValue(/polder_abc/)).toBeNull();
  });

  it('lets several workspaces be chosen, and says what none means', async () => {
    const user = userEvent.setup();
    const calls = show(EVA_NEW, { 'GET /v1/workspaces': TWO, 'PUT /v1/people/eva/sign-in-link': LINK });
    await invite(user);
    await screen.findByText(/No workspace is chosen. Eva Smit can read the open ones/);
    await user.click(screen.getByLabelText('Web shop'));
    expect(screen.queryByText(/No workspace is chosen/)).toBeNull();
    await user.click(screen.getByRole('button', { name: 'Make invitation link' }));
    await screen.findByLabelText('Link');
    expect(sent(calls)).toEqual({ role: 'member', workspaces: ['shop'] });
  });

  it('can invite an admin', async () => {
    const user = userEvent.setup();
    const calls = show(EVA_NEW, { 'GET /v1/workspaces': TWO, 'PUT /v1/people/eva/sign-in-link': LINK });
    await invite(user);
    await choose(user, screen.getByLabelText('Role in the organisation'), 'admin');
    await screen.findByText(/As an admin they can change every workspace anyway/);
    await user.click(screen.getByRole('button', { name: 'Make invitation link' }));
    await screen.findByLabelText('Link');
    expect(sent(calls)).toEqual({ role: 'admin', workspaces: [] });
  });

  it('changes the role of someone with an account', async () => {
    const user = userEvent.setup();
    const calls = show(EVA, { 'PUT /v1/people/eva/role': { status: 204 } });
    expect((await findRow('Eva Smit')).textContent).toMatch(/Member/);
    await pickAction(user, 'Eva Smit', 'Manage sign-in');
    expect(screen.getByRole('button', { name: 'Save role' })).toHaveProperty('disabled', true);
    await choose(user, screen.getByLabelText('Role in the organisation'), 'admin');
    await user.click(screen.getByRole('button', { name: 'Save role' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(sent(calls)).toEqual({ role: 'admin' });
  });

  it('asks before you give up your own role, and says that the last admin stays', async () => {
    const user = userEvent.setup();
    const refusal = {
      status: 409,
      body: { code: 'last_account', title: 'Nobody else can manage all accounts', fix: 'Make someone else an admin first' },
    };
    const calls = show(EVA, { 'PUT /v1/people/noor/role': refusal });
    await pickAction(user, 'Noor Bakker', 'Change role');
    // Nothing else can be done with yourself.
    expect(screen.queryByRole('button', { name: /Block|link/ })).toBeNull();
    await choose(user, screen.getByLabelText('Role in the organisation'), 'member');
    await user.click(screen.getByRole('button', { name: 'Save role' }));
    expect(calls.some((call) => call.method === 'PUT')).toBe(false);
    await user.click(screen.getByRole('button', { name: 'Give up my admin role' }));
    expect((await screen.findByRole('alert')).textContent).toContain('Make someone else an admin first');
    screen.getByRole('dialog');
  });

  it('withdraws an open invitation', async () => {
    const user = userEvent.setup();
    const calls = show(() => [person('eva', 'Eva Smit', 'invited', EXPIRES)], {
      'DELETE /v1/people/eva/sign-in-link': { status: 204 },
    });
    await pickAction(user, 'Eva Smit', 'Manage sign-in');
    await user.click(screen.getByRole('button', { name: 'Withdraw link' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(calls.filter((call) => call.method === 'DELETE')).toHaveLength(1);
  });

  it('makes no link for someone who logs in with GitHub', async () => {
    const user = userEvent.setup();
    show(() => [person('eva', 'Eva Smit', 'active')], {});
    await pickAction(user, 'Eva Smit', 'Manage sign-in');
    expect(screen.queryByLabelText(/Workspaces/)).toBeNull();
    expect(screen.queryByRole('button', { name: /link/i })).toBeNull();
    screen.getByRole('button', { name: 'Block' });
  });

  it('invites someone whose account has no GitHub account', async () => {
    const user = userEvent.setup();
    const calls = show(
      () => [person('eva', 'Eva Smit', 'active')],
      { 'PUT /v1/people/eva/sign-in-link': LINK },
      MANAGER,
      () => [],
      ['eva'],
    );
    expect((await findRow('Eva Smit')).textContent).toMatch(/No GitHub account/);
    await pickAction(user, 'Eva Smit', 'Manage sign-in');
    screen.getByText(/no GitHub account is linked to it/);
    // What they may do stays, so there is nothing to choose.
    expect(screen.queryByRole('checkbox')).toBeNull();
    await user.click(screen.getByRole('button', { name: 'Make invitation link' }));
    await screen.findByLabelText('Link');
    expect(calls.find((call) => call.method === 'PUT')!.body).toEqual({});
  });

  it('blocks and unblocks someone after confirmation', async () => {
    const user = userEvent.setup();
    let isBlocked = false;
    const calls = show(
      () => [person('eva', 'Eva Smit', 'active')],
      {
        'PUT /v1/people/eva/block': { status: 204 },
        'DELETE /v1/people/eva/block': { status: 204 },
      },
      MANAGER,
      () => (isBlocked ? [{ key: 'eva', blocked_at: EXPIRES }] : []),
    );
    await pickAction(user, 'Eva Smit', 'Manage sign-in');
    await user.click(screen.getByRole('button', { name: 'Block' }));
    expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Back' }));
    isBlocked = true;
    await user.click(screen.getByRole('button', { name: 'Block person' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(calls.some((call) => call.method === 'PUT' && call.path === '/v1/people/eva/block')).toBe(true);
    expect((await findRow('Eva Smit')).textContent).toMatch(/Blocked/);

    await pickAction(user, 'Eva Smit', 'Manage sign-in');
    isBlocked = false;
    await user.click(screen.getByRole('button', { name: 'Unblock' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(calls.some((call) => call.method === 'DELETE' && call.path === '/v1/people/eva/block')).toBe(true);
  });
});
