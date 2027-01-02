import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { PolderApp } from './shell/PolderApp';
import { mockApi, TEST_SESSION } from './testing';

describe('API tokens in a product', () => {
  it('is under Settings and points to Hub', async () => {
    const user = userEvent.setup();
    const hub = { key: 'hub', name: 'Polder Hub', description: '', url: 'https://hub.acme.example' };
    mockApi({
      'GET /v1/setup': { body: { needed: false } },
      'GET /v1/session': { body: { ...TEST_SESSION, products: [hub] } },
    });
    window.history.replaceState(null, '', '/');
    render(<PolderApp product="catalog" productName="Catalog" nav={[]} routes={[]} />);
    await user.click(await screen.findByRole('link', { name: 'Settings' }));
    await screen.findByRole('heading', { name: 'API tokens' });
    const link = screen.getByRole('link', { name: /Open API tokens in/ });
    expect(link.getAttribute('href')).toBe('https://hub.acme.example/api-tokens');
  });
});
