import { render, screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { PolderApp } from '@polder/ui';
import { mockApi, TEST_SESSION } from '@polder/ui/testing';
import { account, nav, routes } from './routes';

describe('the menu of Hub', () => {
  it('has Products, People, Workspaces, API tokens and Limits, and no Settings', async () => {
    mockApi({
      'GET /v1/session': { body: { ...TEST_SESSION, permissions: ['people:read', 'accounts:write'] } },
      'GET /v1/products': { status: 500 },
    });
    render(<PolderApp product="hub" productName="Hub" nav={nav} routes={routes} account={account} />);
    const menu = await screen.findByRole('navigation', { name: 'Hub' });
    expect(within(menu).getAllByRole('link').map((link) => link.textContent)).toEqual(['Products', 'People', 'Workspaces', 'API tokens', 'Limits']);
    await screen.findByRole('alert');
  });
});
