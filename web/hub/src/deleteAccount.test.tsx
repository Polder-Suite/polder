import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { browser } from '@polder/ui';
import { mockApi, TEST_SESSION, WithSession } from '@polder/ui/testing';
import { DeleteAccountPage } from './pages/DeleteAccountPage';

const outcome = (name: string, deleted: boolean, needs_admin = false) => ({ name, deleted, needs_admin });
const preview = (...organisations: unknown[]) => ({ body: { organisations } });
const show = () =>
  render(
    <WithSession session={TEST_SESSION}>
      <DeleteAccountPage />
    </WithSession>,
  );
const button = () => screen.getByRole<HTMLButtonElement>('button', { name: 'Delete my account' });

describe('Delete account', () => {
  afterEach(() => vi.restoreAllMocks());

  it('warns what goes, asks to confirm and leaves for the sign-in page', async () => {
    const user = userEvent.setup();
    const go = vi.spyOn(browser, 'go').mockImplementation(() => {});
    const calls = mockApi({
      'GET /v1/account/deletion': preview(outcome('acme', false), outcome('eva', true)),
      'POST /v1/account/delete': { status: 204 },
    });
    show();
    const warning = await screen.findByRole('alert');
    expect(warning.textContent).toContain('eva. Nobody else has an account there.');
    screen.getByText(/In acme you are shown as "Deleted person"/);
    expect(button().disabled).toBe(true);

    await user.click(screen.getByLabelText('I understand that this cannot be undone'));
    await user.click(button());
    await vi.waitFor(() => expect(go).toHaveBeenCalledWith('/sign-in'));
    expect(calls.find((call) => call.method === 'POST')!.body).toEqual({ delete_organisations: ['eva'] });
  });

  it('offers nothing to the only admin', async () => {
    mockApi({ 'GET /v1/account/deletion': preview(outcome('acme', false, true)) });
    show();
    await screen.findByText('You are the only admin of acme.');
    expect(screen.queryByRole('button', { name: 'Delete my account' })).toBeNull();
  });

  it('reads it again and asks again when it changed', async () => {
    const user = userEvent.setup();
    const go = vi.spyOn(browser, 'go').mockImplementation(() => {});
    let organisations = [outcome('acme', false)];
    mockApi({
      'GET /v1/account/deletion': () => preview(...organisations),
      'POST /v1/account/delete': () => {
        organisations = [outcome('acme', true)];
        return { status: 409, body: { code: 'deletion_changed', title: 'It changed', fix: 'Read it again' } };
      },
    });
    show();
    await user.click(await screen.findByLabelText('I understand that this cannot be undone'));
    await user.click(button());
    await screen.findByText(/Nobody else has an account there/);
    screen.getByText('It changed.');
    expect(button().disabled).toBe(true);
    expect(go).not.toHaveBeenCalled();
  });
});
