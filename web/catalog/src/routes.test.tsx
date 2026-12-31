import { render, waitFor } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { matchPath } from '@polder/ui';
import { routes } from './routes';

/** Opens an address and waits for where it sends you. */
async function open(address: string, expected: string) {
  window.history.replaceState(null, '', address);
  const path = window.location.pathname;
  const route = routes.find((each) => matchPath(each.path, path))!;
  const page = render(<>{route.render(matchPath(route.path, path)!)}</>);
  await waitFor(() => expect(window.location.pathname + window.location.search).toBe(expected));
  page.unmount();
}

describe('Old addresses', () => {
  it('go to the items', async () => {
    await open('/', '/items');
    await open('/?owner=orders', '/items?owner=orders');
    await open('/services', '/items?kind=service');
    // On-call links here.
    await open('/services/checkout-api', '/items/checkout-api');
  });
});
