import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { PeoplePage } from './PeoplePage';
import { mockApi, TEST_SESSION, WithSession, type Reply } from './testing';

const MANAGER = { ...TEST_SESSION, permissions: ['people:read', 'people:write', 'accounts:write'] };
const person = (key: string, name: string, sign_in: string, link_expires_at: string | null = null) => ({
  id: `per_${key}`,
  key,
  name,
  email: null,
  sign_in,
  link_expires_at,
});
const EXPIRES = '2027-01-08T12:00:00Z';
const LINK = { body: { secret: 'polder_abc', expires_at: EXPIRES } };

function show(people: () => unknown[], routes: Record<string, Reply>, session = MANAGER) {
  const calls = mockApi({
    'GET /v1/people': () => ({ body: { items: people(), next_cursor: null } }),
    ...routes,
  });
  render(
    <WithSession session={session}>
      <PeoplePage />
    </WithSession>,
  );
  return calls;
}

describe('Sign-in of people', () => {
  it('shows who can sign in, and only offers changes to who may make them', async () => {
    const people = [
      person('noor', 'Noor Bakker', 'active'),
      person('eva', 'Eva Smit', 'invited', EXPIRES),
      person('tom', 'Tom Vos', 'none'),
    ];
    show(() => people, {}, { ...MANAGER, permissions: ['people:read', 'people:write'] });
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
    await user.selectOptions(screen.getByLabelText('What can Eva Smit do?'), 'Only look');
    await user.click(screen.getByRole('button', { name: 'Make invitation link' }));
    const link = await screen.findByLabelText<HTMLInputElement>('Link');
    expect(link.value).toBe(`${window.location.origin}/set-password#polder_abc`);
    expect(document.activeElement).toBe(link);
    expect(calls.find((call) => call.method === 'PUT')!.body).toEqual({ permissions: ['people:read'] });

    await user.click(screen.getByRole('button', { name: 'Copy link' }));
    await screen.findByText('Copied.');
    expect(await navigator.clipboard.readText()).toBe(link.value);
    await user.click(screen.getByRole('button', { name: 'Done' }));
    expect(screen.queryByDisplayValue(/polder_abc/)).toBeNull();
  });

  it.each([
    ['Everything except accounts', ['people:read', 'people:write']],
    ['Everything, also accounts', ['all']],
  ])('sends the permissions of %s', async (choice, permissions) => {
    const user = userEvent.setup();
    const calls = show(() => [person('eva', 'Eva Smit', 'none')], { 'PUT /v1/people/eva/sign-in-link': LINK });
    await user.click(await screen.findByRole('button', { name: 'Invite Eva Smit' }));
    await user.selectOptions(screen.getByLabelText('What can Eva Smit do?'), choice);
    await user.click(screen.getByRole('button', { name: 'Make invitation link' }));
    await screen.findByLabelText('Link');
    expect(calls.find((call) => call.method === 'PUT')!.body).toEqual({ permissions });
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

  it('removes a sign-in after a confirmation, and explains a refusal', async () => {
    const user = userEvent.setup();
    const calls = show(() => [person('eva', 'Eva Smit', 'active')], {
      'DELETE /v1/people/eva/sign-in': {
        status: 403,
        body: { code: 'more_than_you_have', title: 'This needs more', fix: 'Ask someone else' },
      },
    });
    await user.click(await screen.findByRole('button', { name: 'Manage sign-in Eva Smit' }));
    await user.click(screen.getByRole('button', { name: 'Remove sign-in' }));
    screen.getByRole('heading', { name: 'Remove the sign-in of Eva Smit' });
    // The safe choice has the focus.
    expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Back' }));
    expect(calls.some((call) => call.method === 'DELETE')).toBe(false);
    await user.click(screen.getByRole('button', { name: 'Remove sign-in' }));
    expect((await screen.findByRole('alert')).textContent).toContain('This needs more');
  });
});
