import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { WithSession } from '@polder/ui/testing';
import { DocsFrame, HeaderSearch } from './Frame';
import { mockDocs, SESSION } from './testing';

const show = (permissions = SESSION.permissions) =>
  render(
    <WithSession session={{ ...SESSION, permissions }}>
      <HeaderSearch />
      <DocsFrame page="pag_1">text</DocsFrame>
    </WithSession>,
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
    mockDocs();
    window.history.replaceState(null, '', '/pages/pag_1');
    show();
    const link = await screen.findByRole('link', { name: 'New page' });
    expect(link.getAttribute('href')).toBe('/new?parent=pag_1');
  });

  it('offers neither to someone without the permissions', () => {
    mockDocs();
    window.history.replaceState(null, '', '/');
    show([]);
    expect(screen.queryByRole('search')).toBeNull();
    expect(screen.queryByRole('link', { name: 'New page' })).toBeNull();
  });
});
