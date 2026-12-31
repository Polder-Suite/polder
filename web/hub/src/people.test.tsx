import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { mockApi, TEST_SESSION, WithSession, type Reply } from '@polder/ui/testing';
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

function show(
  people: () => unknown[],
  routes: Record<string, Reply>,
  session = MANAGER,
  blocked: () => { key: string; blocked_at: string }[] = () => [],
) {
  const calls = mockApi({
    'GET /v1/people': () => ({ body: { items: people(), next_cursor: null } }),
    'GET /v1/people/blocked': () => ({ body: { items: blocked(), next_cursor: null } }),
    ...routes,
  });
  render(
    <WithSession session={session}>
      <HubPeoplePage />
    </WithSession>,
  );
  return calls;
}

describe('Sign-in of people in Hub', () => {
  it('shows who can sign in, and only offers changes to who may make them', async () => {
    const people = [
      person('noor', 'Noor Bakker', 'active'),
      person('eva', 'Eva Smit', 'invited', EXPIRES),
      person('tom', 'Tom Vos', 'none'),
    ];
    show(() => people, {}, { ...MANAGER, permissions: ['products:use', 'people:read', 'people:write'] });
    await screen.findByRole('row', { name: /Noor Bakker.*Can sign in/ });
    screen.getByRole('row', { name: /Eva Smit.*Invited/ });
    screen.getByRole('row', { name: /Tom Vos.*No sign-in/ });
    expect(screen.queryByRole('button', { name: /Invite|Manage/ })).toBeNull();
  });

  it('makes an invitation and shows the link once', async () => {
    const user = userEvent.setup();
    const calls = show(() => [person('noor', 'Noor Bakker', 'active'), person('eva', 'Eva Smit', 'none')], {
      'PUT /v1/people/eva/sign-in-link': LINK,
    });
    await user.click(await screen.findByRole('button', { name: 'Invite Eva Smit' }));
    // Not for yourself.
    expect(screen.queryByRole('button', { name: 'Manage sign-in Noor Bakker' })).toBeNull();
    await user.selectOptions(screen.getByLabelText('What can Eva Smit do?'), 'Sign in to products');
    await user.click(screen.getByRole('button', { name: 'Make invitation link' }));
    const link = await screen.findByLabelText<HTMLInputElement>('Link');
    expect(link.value).toBe(`${window.location.origin}/set-password#polder_abc`);
    expect(document.activeElement).toBe(link);
    expect(calls.find((call) => call.method === 'PUT')!.body).toEqual({ permissions: ['products:use'] });

    await user.click(screen.getByRole('button', { name: 'Copy link' }));
    await screen.findByText('Copied.');
    expect(await navigator.clipboard.readText()).toBe(link.value);
    await user.click(screen.getByRole('button', { name: 'Done' }));
    expect(screen.queryByDisplayValue(/polder_abc/)).toBeNull();
  });

  it('can invite an administrator of Hub', async () => {
    const user = userEvent.setup();
    const calls = show(() => [person('eva', 'Eva Smit', 'none')], { 'PUT /v1/people/eva/sign-in-link': LINK });
    await user.click(await screen.findByRole('button', { name: 'Invite Eva Smit' }));
    await user.selectOptions(screen.getByLabelText('What can Eva Smit do?'), 'Also manage Hub: people and products');
    await user.click(screen.getByRole('button', { name: 'Make invitation link' }));
    await screen.findByLabelText('Link');
    expect(calls.find((call) => call.method === 'PUT')!.body).toEqual({ permissions: ['all'] });
  });

  it('withdraws an open invitation', async () => {
    const user = userEvent.setup();
    const calls = show(() => [person('eva', 'Eva Smit', 'invited', EXPIRES)], {
      'DELETE /v1/people/eva/sign-in-link': { status: 204 },
    });
    await user.click(await screen.findByRole('button', { name: 'Manage sign-in Eva Smit' }));
    await user.click(screen.getByRole('button', { name: 'Withdraw link' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(calls.filter((call) => call.method === 'DELETE')).toHaveLength(1);
  });

  it('makes a link for a new password without permissions', async () => {
    const user = userEvent.setup();
    const calls = show(() => [person('eva', 'Eva Smit', 'active')], { 'PUT /v1/people/eva/sign-in-link': LINK });
    await user.click(await screen.findByRole('button', { name: 'Manage sign-in Eva Smit' }));
    expect(screen.queryByLabelText('What can Eva Smit do?')).toBeNull();
    await user.click(screen.getByRole('button', { name: 'Make password link' }));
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
    await user.click(await screen.findByRole('button', { name: 'Manage sign-in Eva Smit' }));
    await user.click(screen.getByRole('button', { name: 'Block' }));
    expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Back' }));
    isBlocked = true;
    await user.click(screen.getByRole('button', { name: 'Block person' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(calls.some((call) => call.method === 'PUT' && call.path === '/v1/people/eva/block')).toBe(true);
    await screen.findByRole('row', { name: /Eva Smit.*Blocked/ });

    await user.click(screen.getByRole('button', { name: 'Manage sign-in Eva Smit' }));
    isBlocked = false;
    await user.click(screen.getByRole('button', { name: 'Unblock' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(calls.some((call) => call.method === 'DELETE' && call.path === '/v1/people/eva/block')).toBe(true);
  });
});
