import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { mockApi } from '@polder/ui/testing';
import { NameOrganisation } from './pages/NameOrganisation';

const terms = { terms_url: 'https://polder.example/terms', privacy_url: 'https://polder.example/privacy' };
const show = (given: typeof terms | null) =>
  render(
    <NameOrganisation product="hub" needed={{ state: 'n', suggested_name: 'eva', terms: given }} onMade={vi.fn()} />,
  );
const button = () => screen.getByRole<HTMLButtonElement>('button', { name: 'Create organisation' });

describe('the terms at sign-up', () => {
  it('have to be ticked, and are linked', async () => {
    const user = userEvent.setup();
    const calls = mockApi({ 'POST /v1/github/organisation': { body: {} } });
    show(terms);
    const box = screen.getByLabelText<HTMLInputElement>('I accept the terms of service');
    expect(box.checked).toBe(false);
    expect(button().disabled).toBe(true);
    expect(screen.getByRole('link', { name: 'terms of service' }).getAttribute('href')).toBe(terms.terms_url);
    expect(screen.getByRole('link', { name: 'privacy statement' }).getAttribute('href')).toBe(terms.privacy_url);

    await user.click(box);
    await user.click(button());
    expect(calls.at(-1)!.body).toEqual({ state: 'n', organisation: 'eva', accept_terms: true });
  });

  it('are not there on an installation without them', () => {
    mockApi({});
    show(null);
    expect(screen.queryByRole('checkbox')).toBeNull();
    expect(screen.queryByRole('link')).toBeNull();
    expect(button().disabled).toBe(false);
  });
});
