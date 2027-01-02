import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { WithSession, WithWorkspaces } from '@polder/ui/testing';
import { DocsFrame, HeaderSearch } from './Frame';
import { COLLECTION, mockDocs, SESSION, writes } from './testing';

const show = (permissions = SESSION.permissions, Around = WithSession) =>
  render(
    <Around session={{ ...SESSION, permissions }}>
      <HeaderSearch />
      <DocsFrame page="pag_1">text</DocsFrame>
    </Around>,
  );

describe('Around a page', () => {
  it('searches from the header', async () => {
    const user = userEvent.setup();
    mockDocs();
    window.history.replaceState(null, '', '/');
    show();
    await user.type(screen.getByRole('searchbox', { name: 'Search pages' }), 'roll back{Enter}');
    expect(window.location.pathname + window.location.search).toBe('/search?q=roll+back');
    expect(screen.queryByRole('search')).toBeNull();
  });

  it('makes a page under the one on screen', async () => {
    const user = userEvent.setup();
    mockDocs();
    window.history.replaceState(null, '', '/pages/pag_1');
    show();
    await user.click(await screen.findByRole('button', { name: 'New' }));
    const link = screen.getByRole('link', { name: 'New page' });
    expect(link.getAttribute('href')).toBe('/new?parent=pag_1');
  });

  it('makes a collection from the same button', async () => {
    const user = userEvent.setup();
    const calls = mockDocs({ 'POST /v1/collections': { status: 201, body: { ...COLLECTION, id: 'col_2', name: 'Runbooks' } } });
    window.history.replaceState(null, '', '/pages/pag_1');
    show(undefined, WithWorkspaces);
    await user.click(await screen.findByRole('button', { name: 'New' }));
    await user.click(screen.getByRole('button', { name: 'New collection' }));
    await user.type(screen.getByRole('textbox', { name: 'Name' }), ' Runbooks {Enter}');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(writes(calls).map((call) => call.body)).toEqual([{ workspace: 'payments', name: 'Runbooks' }]);
    expect(window.location.pathname).toBe('/');
  });

  it('keeps the dialog open when a collection cannot be made', async () => {
    const user = userEvent.setup();
    mockDocs({ 'POST /v1/collections': { status: 409, body: { error: { code: 'conflict', message: 'There is one already.' } } } });
    window.history.replaceState(null, '', '/');
    show();
    await user.click(await screen.findByRole('button', { name: 'New' }));
    await user.click(screen.getByRole('button', { name: 'New collection' }));
    await user.type(screen.getByRole('textbox', { name: 'Name' }), 'Handbook{Enter}');
    expect(await screen.findByRole('alert')).toBeTruthy();
    expect(screen.getByRole('dialog')).toBeTruthy();
  });

  it('offers neither to someone without the permissions', () => {
    mockDocs();
    window.history.replaceState(null, '', '/');
    show([]);
    expect(screen.queryByRole('search')).toBeNull();
    expect(screen.queryByRole('button', { name: 'New' })).toBeNull();
  });
});
