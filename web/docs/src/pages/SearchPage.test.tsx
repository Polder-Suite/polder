import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { WithSession } from '@polder/ui/testing';
import { list, mockDocs, SESSION } from '../testing';
import { SearchPage } from './SearchPage';

const show = () =>
  render(
    <WithSession session={SESSION}>
      <SearchPage />
    </WithSession>,
  );

describe('Search', () => {
  it('shows the heading and excerpt as text, and links to the section', async () => {
    const user = userEvent.setup();
    mockDocs({
      'GET /v1/search?q=roll+back': list({
        page: 'pag_1',
        title: 'Card payments failing',
        workspace: 'payments',
        kind: 'runbook',
        heading: 'Roll back',
        anchor: 'roll-back',
        excerpt: 'Run <b>this</b> **now**',
        link: '/pages/pag_1#roll-back',
      }),
    });
    show();
    await user.type(screen.getByLabelText('Words to find'), 'roll back');
    await user.click(screen.getByRole('button', { name: 'Search' }));
    const link = await screen.findByRole('link', { name: 'Card payments failing › Roll back' });
    expect(link.getAttribute('href')).toBe('/pages/pag_1#roll-back');
    screen.getByText('Run <b>this</b> **now**');
    expect(document.querySelector('b, strong')).toBeNull();
    // With one workspace, a result says nothing about it.
    expect(screen.queryByText(/Workspace/)).toBeNull();
  });

  it('says when there is nothing', async () => {
    mockDocs({ 'GET /v1/search?q=nothing': list() });
    window.history.replaceState(null, '', '/search?q=nothing');
    show();
    await screen.findByRole('heading', { name: 'Nothing found for “nothing”' });
    screen.getByText('Try fewer words, another spelling.');
  });
});
