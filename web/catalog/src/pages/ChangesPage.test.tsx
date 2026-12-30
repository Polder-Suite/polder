import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { mockApi, TEST_SESSION, WithSession } from '@polder/ui/testing';
import { list } from '../testing';
import { ChangesPage } from './ChangesPage';

const change = (id: string, at: string, title: string) => ({
  id,
  service: 'web',
  at,
  title,
  version: null,
  url: null,
});
const services = list({ key: 'web', name: 'Web shop', description: null, owner: null, missing: false });
const show = () =>
  render(
    <WithSession session={{ ...TEST_SESSION, permissions: ['services:read'] }}>
      <ChangesPage />
    </WithSession>,
  );

describe('Changes page', () => {
  it('groups by day, loads more and filters by service and period through the address', async () => {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date('2027-01-04T15:00:00Z'));
    const user = userEvent.setup();
    mockApi({
      'GET /v1/services?limit=200': services,
      'GET /v1/changes?limit=50': {
        body: { items: [change('b', '2027-01-04T12:00:00Z', 'Today one')], next_cursor: 'b' },
      },
      'GET /v1/changes?limit=50&cursor=b': list(change('a', '2027-01-03T12:00:00Z', 'Yesterday one')),
      'GET /v1/changes?limit=50&service=web': list(),
      'GET /v1/changes?limit=50&service=web&since=2027-01-04T14%3A00%3A00.000Z': list(
        change('c', '2027-01-04T14:30:00Z', 'Just now'),
      ),
    });
    show();
    await screen.findByText('Today one');
    screen.getByRole('heading', { name: 'Today' });
    await user.click(screen.getByRole('button', { name: 'Load more' }));
    await screen.findByRole('heading', { name: 'Yesterday' });

    await user.selectOptions(screen.getByLabelText('Service'), 'web');
    await screen.findByRole('heading', { name: 'No changes match' });
    await user.selectOptions(screen.getByLabelText('Period'), 'hour');
    await screen.findByText('Just now');
    expect(window.location.search).toBe('?service=web&period=hour');
  });

  it('shows the error and tries again', async () => {
    const user = userEvent.setup();
    let broken = true;
    mockApi({
      'GET /v1/services?limit=200': services,
      'GET /v1/changes?limit=50': () => (broken ? { status: 500, body: { title: 'Broken', fix: 'Wait' } } : list()),
    });
    show();
    expect((await screen.findByRole('alert')).textContent).toContain('Broken');
    broken = false;
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    await screen.findByRole('heading', { name: 'There are no changes yet' });
  });
});
