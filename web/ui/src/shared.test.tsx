import { act, render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { api } from './api';
import { useSharedData } from './shared';
import { mockApi } from './testing';

function Reader({ name }: { name: string }) {
  const found = useSharedData('/v1/things', (signal) => api.get<{ count: number }>('/v1/things', { signal }));
  return (
    <p>
      {name}: {found.data?.count ?? 'none'}
      {found.error !== undefined && ' (failed)'}
    </p>
  );
}

describe('shared data', () => {
  it('is loaded once for all readers, and again after a change', async () => {
    let count = 1;
    let down = false;
    const calls = mockApi({
      'GET /v1/things': () => (down ? { status: 500 } : { body: { count } }),
      'PUT /v1/things/a': { status: 204 },
    });
    render(
      <>
        <Reader name="menu" />
        <Reader name="page" />
      </>,
    );
    await screen.findByText('menu: 1');
    screen.getByText('page: 1');
    expect(calls).toHaveLength(1);

    count = 2;
    await act(() => api.put('/v1/things/a', {}));
    await screen.findByText('page: 2');
    screen.getByText('menu: 2');
    expect(calls.filter((call) => call.method === 'GET')).toHaveLength(2);

    // What was there stays when loading fails.
    down = true;
    await act(() => api.put('/v1/things/a', {}));
    await waitFor(() => screen.getByText('menu: 2 (failed)'));
  });
});
