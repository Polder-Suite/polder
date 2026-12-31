import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { WithSession, choose } from '@polder/ui/testing';
import { list, mockDocs, PAYMENTS, SESSION } from '../testing';
import { SearchPage } from './SearchPage';

const show = () =>
  render(
    <WithSession session={SESSION}>
      <SearchPage spaces={[PAYMENTS]} />
    </WithSession>,
  );

describe('Search', () => {
  it('shows the workspace, heading and excerpt as text, and links to the section', async () => {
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
    screen.getByText('Payments', { selector: 'span.pl-muted' });
  });

  it('filters by workspace and says when there is nothing', async () => {
    const user = userEvent.setup();
    mockDocs({ 'GET /v1/search?q=nothing': list(), 'GET /v1/search?q=nothing&workspace=payments': list() });
    window.history.replaceState(null, '', '/search?q=nothing');
    show();
    await screen.findByRole('heading', { name: 'Nothing found for “nothing”' });
    await choose(user, screen.getByLabelText('In workspace'), 'payments');
    expect(window.location.search).toBe('?q=nothing&workspace=payments');
    await screen.findByText(/or all workspaces/);
  });
});
